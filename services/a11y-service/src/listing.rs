//! Asking every application for its windows, together (#1257 review, H3 and N2; round 5, H-A and
//! M-A).
//!
//! Any connection can be an application: `Embed` on the registry is how real ones register, and
//! nothing stops a program registering a hundred that never answer. Asked one after another, each
//! under its own limit, thirteen of them used up the whole listing. So the applications are asked
//! together, sixteen at a time, each under [`APP_LIMIT`]; the ones a caller already knows to be
//! slow are not asked at all; at most [`MAX_APPS`] are asked in one listing; and whatever was not
//! heard from is listed as unanswered, never as gone.
//!
//! # Who is asked first
//!
//! The registry names applications in the order they registered, and a listing is cut at its
//! limit, so asking in that order would let any program that registered early, and answers
//! slowly, keep every later application out of every listing. A listing asks, in this order:
//!
//! 1. connections with a window waiting to be learned (`Plan::waiting`);
//! 2. connections the model holds windows of (`Plan::known`);
//! 3. the rest, starting from a cursor that moves past where the last listing stopped
//!    ([`Listing::next_cursor`]).
//!
//! So an application the registry named last is reached in at most ⌈N ÷ heard per listing⌉
//! listings, however many slow ones came before it. What a listing did not hear from is counted
//! ([`Listing::not_heard`], [`Listing::cut`]) so the model can say it is not whole.
//!
//! Generic over what one application is asked, so the loop can be tested without a bus.

use std::collections::HashSet;
use std::future::Future;
use std::time::Duration;

use futures_util::stream::{self, StreamExt};
use tokio::time::Instant;

use crate::handles::Reference;
use crate::screen::{WindowInfo, MAX_PER_CONNECTION};

/// The longest one application may take to list its own windows. One that is frozen costs a
/// listing this much, and is reported as not having answered: it has not closed its windows.
pub const APP_LIMIT: Duration = Duration::from_millis(400);

/// The longest all the applications of one listing may take together. What was heard by then
/// counts; the rest is reported as unanswered.
///
/// Short, because a listing blocks the watcher for as long as it takes: an honest application
/// answers in a few milliseconds, and one that has not by now is "unanswered", which never
/// closes anything (#1257 review, M1).
pub const LISTING_LIMIT: Duration = Duration::from_secs(1);

/// Applications asked at the same time.
pub const AT_ONCE: usize = 16;

/// Applications asked in one listing at most. The rest are listed as unanswered if the model
/// holds a window of them, and are otherwise only counted.
pub const MAX_APPS: usize = 256;

/// Who a listing asks first, and where the rest begin.
#[derive(Default)]
pub struct Plan {
    /// Connections with a window waiting to be learned.
    pub waiting: HashSet<String>,
    /// Connections the model holds windows of.
    pub known: HashSet<String>,
    /// Where, in the registry's order, the rest are started from.
    pub cursor: usize,
}

/// What a walk of every application found.
#[derive(Default)]
pub struct Listing {
    pub windows: Vec<(Reference, WindowInfo)>,
    /// The applications this listing asked or skipped, up to [`MAX_APPS`]: the connections the
    /// model may ask about, whether or not they have a window.
    pub apps: Vec<String>,
    /// Connections that did not list their windows within [`APP_LIMIT`], were not asked because
    /// they are slow or because there were too many, or were not heard from before the listing's
    /// own limit. Their windows are not in `windows`, and are not thereby closed. Bounded: past
    /// [`MAX_APPS`], only connections the model holds windows of are named.
    pub unanswered: HashSet<String>,
    /// Each application that was asked and heard from within the listing's limit, for the
    /// watcher's ration of time.
    pub asked: Vec<Asked>,
    /// Applications this listing did not hear from, for any reason, counted in full.
    pub not_heard: u32,
    /// The listing's own limit stopped it before everyone it asked had answered.
    pub cut: bool,
    /// Where the next listing starts the rest from.
    pub next_cursor: usize,
}

impl Listing {
    /// Every registered application was asked and heard from: nothing was skipped, silent or cut.
    pub fn whole(&self) -> bool {
        self.not_heard == 0 && !self.cut
    }
}

/// What one application said about its windows: the ones it gave, and whether that is all of
/// them. One whose children could not all be read, or one of whose windows could not be asked
/// about, is heard in part: what it gave is kept, and the rest is not taken to be gone (#1257
/// round 6, H2).
pub struct Heard {
    pub windows: Vec<(Reference, WindowInfo)>,
    pub whole: bool,
}

impl From<Vec<(Reference, WindowInfo)>> for Heard {
    fn from(windows: Vec<(Reference, WindowInfo)>) -> Self {
        Self { windows, whole: true }
    }
}

/// One application a listing asked, and what it cost.
pub struct Asked {
    pub connection: String,
    pub took: Duration,
    /// False: it did not answer within [`APP_LIMIT`].
    pub answered: bool,
}

/// Whether an application was heard whole: its children were all read, and all were within
/// what the model keeps, and no window of them failed to be asked about.
pub fn heard_whole(children_read: Option<usize>, windows_failed: bool) -> bool {
    children_read.is_some_and(|n| n <= MAX_PER_CONNECTION) && !windows_failed
}

/// As many of an application's children as the model would keep for one connection: a program
/// announcing thousands is not walked (#1257 review, L5).
pub fn windows_kept<T>(children: Vec<T>) -> Vec<T> {
    children.into_iter().take(MAX_PER_CONNECTION).collect()
}

/// The order a listing asks in: waiting, then known, then the rest from the cursor. Returns the
/// registry's indexes.
fn order(apps: &[Reference], plan: &Plan) -> Vec<usize> {
    let n = apps.len();
    let start = if n == 0 { 0 } else { plan.cursor % n };
    let mut indexes: Vec<usize> = (0..n).collect();
    let rank = |index: usize| -> (u8, usize) {
        let name = &apps[index].0;
        if plan.waiting.contains(name) {
            (0, index)
        } else if plan.known.contains(name) {
            (1, index)
        } else {
            (2, (index + n - start) % n)
        }
    };
    indexes.sort_by_key(|index| rank(*index));
    indexes
}

/// Ask each of `apps` for its windows with `per_app`, at most [`AT_ONCE`] at a time, in the order
/// of `plan`, none that `skip` names, and all of it within `overall`.
pub async fn list_apps<F, Fut>(apps: Vec<Reference>, plan: &Plan, skip: impl Fn(&str) -> bool, per_app: F, overall: Duration) -> Listing
where
    F: Fn(Reference) -> Fut,
    Fut: Future,
    Fut::Output: Into<Heard>,
{
    let mut listing = Listing::default();
    let ordered = order(&apps, plan);
    let names: Vec<String> = apps.iter().map(|app| app.0.clone()).collect();
    let mut slots: Vec<Option<Reference>> = apps.into_iter().map(Some).collect();
    let mut asked = Vec::new();
    // Not asked, or asked and not heard, for want of room or time: where the next listing starts.
    let mut unreached = HashSet::new();
    for (place, index) in ordered.iter().copied().enumerate() {
        let Some(app) = slots[index].take() else { continue };
        let known = plan.waiting.contains(&app.0) || plan.known.contains(&app.0);
        if place < MAX_APPS {
            listing.apps.push(app.0.clone());
        }
        if place >= MAX_APPS || skip(&app.0) {
            listing.not_heard += 1;
            // Only those the model holds windows of need to be protected from being closed.
            if place < MAX_APPS || known {
                listing.unanswered.insert(app.0.clone());
            }
            if place >= MAX_APPS {
                unreached.insert(index);
            }
        } else {
            asked.push((index, app));
        }
    }
    let asked_names: Vec<(usize, String)> = asked.iter().map(|(index, app)| (*index, app.0.clone())).collect();
    let mut answered: Vec<(usize, Vec<(Reference, WindowInfo)>)> = Vec::new();
    let mut heard = HashSet::new();
    let mut partial = 0;
    let work = async {
        let mut results = stream::iter(asked)
            .map(|(index, app)| {
                let name = app.0.clone();
                let question = per_app(app);
                async move {
                    let started = Instant::now();
                    let found: Option<Heard> = tokio::time::timeout(APP_LIMIT, question).await.ok().map(Into::into);
                    (index, name, started.elapsed(), found)
                }
            })
            .buffer_unordered(AT_ONCE);
        while let Some((index, name, took, found)) = results.next().await {
            heard.insert(name.clone());
            listing.asked.push(Asked { connection: name.clone(), took, answered: found.is_some() });
            match found {
                Some(heard) => {
                    if !heard.whole {
                        // Heard, but not all of it: its other windows are not gone.
                        partial += 1;
                        listing.unanswered.insert(name);
                    }
                    answered.push((index, heard.windows));
                }
                None => {
                    listing.unanswered.insert(name);
                }
            }
        }
    };
    // Whatever was heard before the limit counts; the rest is unanswered.
    listing.cut = tokio::time::timeout(overall, work).await.is_err();
    let silent = listing.asked.iter().filter(|asked| !asked.answered).count();
    let mut not_reached = 0;
    for (index, name) in asked_names.iter().filter(|(_, name)| !heard.contains(name)) {
        listing.unanswered.insert(name.clone());
        unreached.insert(*index);
        not_reached += 1;
    }
    listing.not_heard += (silent + not_reached + partial) as u32;
    // Where the rest start next time: the first of them that was asked and not heard.
    let is_rest = |index: &usize| !plan.waiting.contains(&names[*index]) && !plan.known.contains(&names[*index]);
    listing.next_cursor = ordered.iter().find(|index| unreached.contains(index) && is_rest(index)).copied().unwrap_or(0);
    // In the order the registry named them, whichever answered first.
    answered.sort_by_key(|(index, _)| *index);
    listing.windows = answered.into_iter().flat_map(|(_, windows)| windows).collect();
    listing
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
