//! The shell's one stack of open windows and screens, live (#1653).
//!
//! The pure rules are `yantrik_shell_core::window_stack`. This module keeps the one instance, feeds
//! it from the three places that know something (the compositor's stream: app windows, minimised
//! marks and who has focus; `open_screens`: which screen the shell shows and which closed; the
//! shell's own deliberate raises), and carries out what it says when the compositor's front is not
//! what the stack says.
//!
//! No loop: the requests the plan makes cause focus events, and those events come back through
//! [`stream`]. By then the compositor's front is what the stack says, so [`Stack::matches`] is true
//! and nothing is asked. A plan that is still not matched (a request the compositor ignored) is held
//! back by [`Gate`] for [`Gate::HOLD_MS`] instead of being repeated on every event.

use std::sync::Mutex;
use std::time::Instant;

use yantrik_shell_core::window_stack::{Click, Compositor, Gate, Key, Request, Stack};

struct Live {
    stack: Stack,
    gate: Gate,
    /// The compositor's front as of the last batch of events.
    front: Compositor,
    /// The shell shows the desktop or a window screen (not boot, lock, login): only then is the
    /// stack the screen.
    applies: bool,
    /// The screen the shell showed at the last reading. The stack is told only when it CHANGES:
    /// every dock refresh reads the same screen again, and treating each reading as "this screen
    /// was just brought forward" put Settings back above an app the person had just clicked
    /// (VM 541, round 2).
    last_screen: Option<Option<i32>>,
    /// The stack has changed under the compositor (its front app was minimised or closed, a screen
    /// was put away, a screen was asked for) and the screen has not been put right yet. Only a
    /// change like that restacks: a click on the dock or the bar activates the shell and changes
    /// nothing in the stack, so it asks for nothing.
    dirty: bool,
    /// Apps being put away together (show desktop) and until when (ms): the compositor's reading
    /// that one of them is not minimised YET is not taken for the person restoring it.
    putting_away: Vec<(u64, u64)>,
    /// An app window has been seen: until then the stack knows nothing of the compositor.
    seen: bool,
    /// The front app may be beside the Lens while the keyboard stays with the shell.
    beside_chat: bool,
    /// Last app to hold the keyboard beside chat. Mapping a new window is not a focus change.
    chat_lender: Option<u64>,
    /// At chat close keyboard focus does not tell us what is on top. Reconcile once.
    restack_chat: bool,
}

impl Live {
    fn new() -> Self {
        Live { stack: Stack::new(), gate: Gate::default(), front: Compositor::Unknown, applies: true, last_screen: None, dirty: false, putting_away: Vec::new(), seen: false, beside_chat: false, chat_lender: None, restack_chat: false }
    }

    fn chat_took_keys(&mut self, lender: Option<u64>) {
        self.chat_lender = lender;
        self.stack.cover();
        self.front = Compositor::Shell;
        self.set_chat(true);
    }

    fn set_chat(&mut self, open: bool) {
        if open {
            self.restack_chat = false;
        } else if self.beside_chat {
            self.restack_chat = true;
            if let Some(id) = self.chat_lender.take() {
                // Never revive a closed or minimised window, or cover a screen just chosen.
                if self.stack.visible().contains(&Key::App(id)) {
                    self.stack.app_focused(id);
                }
            }
        }
        self.beside_chat = open;
    }

    fn needs_restack(&self) -> bool {
        self.restack_chat || (self.front != Compositor::Unknown && !self.stack.matches(self.front))
    }

    fn chat_holds_keys(&self) -> bool {
        self.beside_chat && !matches!(self.front, Compositor::App(_))
    }
}

/// Independent of deliberate covers. Clicking an app ends a cover, but a click
/// back into the composer must still be allowed to keep the keyboard there.
pub(crate) fn beside_chat(open: bool) {
    with(|l| l.set_chat(open));
}

pub(crate) fn chat_took_keys(lender: Option<u64>) {
    with(|l| l.chat_took_keys(lender));
}

pub(crate) fn chat_beside_app() -> bool {
    with(|l| l.beside_chat)
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// Plans are carried out one at a time: a second waits for the first to finish.
static RUNNING: Mutex<()> = Mutex::new(());
/// A plan was held back by the gate and a look is booked for when the hold ends.
static LOOK_BOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn with<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut g = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Live::new))
}

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Whether the shell's own raises are someone else's to make: while an approval card waits,
/// `card_watch` owns what is in front (it brings the shell back over whatever covers the card, and
/// `card_front` hands the screen back when the card is answered). The stack asks for nothing then,
/// so a program that maps, unmaps or minimises its own windows cannot move anything over a card,
/// and cannot make `card_watch` spend its raises.
fn blocked() -> bool {
    crate::card_watch::waiting()
}

/// After a change: the requests to make now. Nothing unless the stack changed under the compositor
/// (`dirty`), the compositor's front is known (labwc reports a focus change as a deactivation, a
/// gap with nothing activated, and an activation: the gap is not a front), and it is not what the
/// stack says. A plan taken is not asked for again however the compositor answers it: a refused
/// activation does not fire for ever.
fn due(l: &mut Live, blocked: bool) -> Vec<Request> {
    if l.chat_holds_keys() {
        l.dirty = false;
        return Vec::new();
    }
    if blocked {
        l.restack_chat = false;
        // One owner of the hand-back: while a card waits `card_watch` has the front, and when it
        // is answered `card_front` hands the screen back. What the stack owed meanwhile is not
        // asked for afterwards; it learns the result from the focus events.
        l.dirty = false;
        return Vec::new();
    }
    if !l.dirty || !l.applies || (l.front == Compositor::Unknown && !l.restack_chat) {
        return Vec::new();
    }
    if l.restack_chat && l.stack.covers() {
        // cover_ended runs after the new screen has joined the stack.
        return Vec::new();
    }
    if !l.needs_restack() {
        l.dirty = false;
        return Vec::new();
    }
    let plan = l.stack.plan();
    if l.gate.allow(&plan, now_ms()) {
        l.dirty = false;
        plan
    } else {
        Vec::new()
    }
}

/// Look again once the gate's hold has ended, for a plan it held back. One look at a time.
fn book_a_look() {
    if LOOK_BOOKED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("yos-restack-look".to_string()).spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(Gate::HOLD_MS + 25));
        LOOK_BOOKED.store(false, std::sync::atomic::Ordering::Release);
        let plan = with(|l| due(l, blocked()));
        carry_out(plan);
    });
}

/// After a change: take what is due, and book a look if the gate held a plan back.
fn settle(l: &mut Live) -> Vec<Request> {
    let (plan, look) = settle_with(l, blocked());
    if look {
        book_a_look();
    }
    plan
}

/// [`settle`] without the thread: the plan due, and whether a plan is still owed that the gate held
/// back (so a look should be booked for when the hold ends).
fn settle_with(l: &mut Live, blocked: bool) -> (Vec<Request>, bool) {
    let plan = due(l, blocked);
    let look = plan.is_empty() && l.dirty && l.applies && !blocked && l.needs_restack() && !(l.restack_chat && l.stack.covers());
    (plan, look)
}

/// What a queued plan does when its turn comes (it has taken `RUNNING`).
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    /// Still what the stack asks for: carry it out.
    Run,
    /// The stack has moved on: the screen is still owed, so it is planned again (through the gate,
    /// which may hold it: the plan is then empty and a look is booked). Carry this out instead.
    Replan(Vec<Request>, bool),
    /// A card waits: the stack asks for nothing.
    Skip,
}

fn on_turn(l: &mut Live, plan: &[Request], blocked: bool) -> Turn {
    if blocked || l.chat_holds_keys() {
        return Turn::Skip;
    }
    if l.applies && l.stack.plan() == plan {
        // The plan can be superseded while queued. Only the one that
        // actually runs settles the front after the chat has closed.
        l.restack_chat = false;
        return Turn::Run;
    }
    let (again, look) = replan_with(l, blocked);
    Turn::Replan(again, look)
}

/// Carry the requests out off the calling thread, one plan at a time: raising the shell asks
/// `wlrctl` and waits.
fn carry_out(plan: Vec<Request>) {
    if plan.is_empty() {
        return;
    }
    tracing::debug!(step_count = plan.len(), "putting the screen back as the stack says");
    let _ = std::thread::Builder::new().name("yos-restack".to_string()).spawn(move || {
        let _one_at_a_time = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        // Read again now that this plan's turn has come: a slow raise ahead of it may have outlived
        // what the plan was for. A card that has come up since is not covered either.
        match with(|l| on_turn(l, &plan, blocked())) {
            Turn::Run => {}
            Turn::Skip => return,
            Turn::Replan(again, look) => {
                if look {
                    book_a_look();
                }
                carry_out(again);
                return;
            }
        }
        for request in plan {
            match request {
                // The shell's screen is already what the stack says: it is where the stack learns it.
                Request::ShowDesktop | Request::ShowScreen(_) => {}
                Request::RaiseShell => {
                    if let Err(why) = crate::windows::raise_shell_as_stack() {
                        tracing::debug!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "could not raise the shell for the stack");
                    }
                }
                Request::Activate(id) => {
                    if with(|l| l.chat_holds_keys()) || blocked() {
                        return;
                    }
                    if !crate::toplevel_watch::activate(id) {
                        tracing::debug!(id, "could not activate a window for the stack");
                    }
                }
            }
        }
    });
}

/// A queued plan was not wanted any more by the time its turn came: owe the screen again.
fn replan_with(l: &mut Live, blocked: bool) -> (Vec<Request>, bool) {
    if !l.applies {
        return (Vec::new(), false);
    }
    l.dirty = true;
    settle_with(l, blocked)
}

/// What one batch of the compositor's events says: every app window (the shell's own excluded) with
/// whether it is minimised, and what is in front.
fn take_stream(l: &mut Live, apps: &[(u64, bool)], front: Compositor, blocked: bool) {
    l.seen = true;
    l.front = front;
    let before = l.stack.front();
    let now = now_ms();
    l.putting_away.retain(|(id, until)| *until > now && apps.iter().any(|(a, down)| a == id && !*down));
    let adjusted: Vec<(u64, bool)> =
        apps.iter().map(|(id, down)| (*id, *down || l.putting_away.iter().any(|(p, _)| p == id))).collect();
    l.stack.sync_apps(&adjusted);
    if l.chat_lender.is_some_and(|id| !l.stack.contains(Key::App(id)) || l.stack.is_minimized(Key::App(id))) {
        l.chat_lender = None;
    }
    if let Compositor::App(id) = front {
        // Nothing waits on the shell: an app taking the focus is the person's choice, and the
        // shell stops covering. While a card waits it is not, and the mark stays.
        if !blocked {
            l.chat_lender = l.beside_chat.then_some(id);
            l.stack.uncover();
        }
        l.stack.app_focused(id);
    }
    if l.stack.front() != before && !l.stack.matches(front) {
        l.dirty = true;
    }
}

/// The compositor's windows after a batch of events (once per batch, not once per `done`).
pub fn stream(apps: &[(u64, bool)], front: Compositor) {
    let plan = with(|l| {
        take_stream(l, apps, front, blocked());
        settle(l)
    });
    carry_out(plan);
}

fn note_screen(l: &mut Live, screen: Option<i32>, applies: bool) {
    l.applies = applies;
    if applies && l.last_screen != Some(screen) {
        l.stack.shell_shows(screen);
        l.dirty = true;
    }
    l.last_screen = Some(screen);
}

/// The shell shows `screen` (`None`: the desktop). `applies` is false for boot, lock and login.
pub fn screen_shown(screen: Option<i32>, applies: bool) {
    let plan = with(|l| {
        note_screen(l, screen, applies);
        settle(l)
    });
    carry_out(plan);
}

/// The shell shows `screen` and is about to be raised over the apps. Only noted, nothing is asked for: a raise while the stack still has
/// the screen just left would be taken for that screen's own, and the app window would come back over the panel.
pub fn screen_noted(screen: Option<i32>, applies: bool) {
    with(|l| note_screen(l, screen, applies));
}

/// A screen was closed.
pub fn screen_closed(screen: i32) {
    let plan = with(|l| {
        l.stack.close(Key::Screen(screen));
        l.dirty = true;
        settle(l)
    });
    carry_out(plan);
}

/// The person asked for this screen (the dock, the switcher): it comes to the top even when the
/// shell was already on it, under an app window.
pub fn screen_brought_forward(screen: i32) {
    with(|l| {
        l.stack.bring_to_top(Key::Screen(screen));
        l.last_screen = Some(Some(screen));
        l.front = Compositor::Unknown;
    });
}

/// The apps in `ids` are being put away together (show desktop): the stack takes them as minimised
/// now, so the front it holds is not one that is "owed" a replacement. Asks for nothing.
pub fn all_put_away(ids: &[u64]) {
    with(|l| put_away(l, ids));
}

/// How long the compositor is given to catch up with windows being put away together.
const PUT_AWAY_GRACE_MS: u64 = 2_000;

fn put_away(l: &mut Live, ids: &[u64]) {
    let until = now_ms() + PUT_AWAY_GRACE_MS;
    for id in ids {
        l.stack.minimize(Key::App(*id));
        l.putting_away.push((*id, until));
    }
}

/// Windows that show desktop could not minimise: they are not put away after all, so the stack
/// does not hold them as minimised and the compositor's reading is believed again.
pub fn not_put_away(ids: &[u64]) {
    with(|l| unput(l, ids));
}

fn unput(l: &mut Live, ids: &[u64]) {
    l.putting_away.retain(|(id, _)| !ids.contains(id));
    for id in ids {
        l.stack.unminimize(Key::App(*id));
    }
}

/// The Lens, a bar panel, the launcher, the switcher or the palette closed and none of them is
/// still open: the shell stops covering the apps on purpose, and the apps that were visible are
/// visible again. Whatever was chosen in it has told the stack first (`app_brought_forward`). While
/// a card waits it does nothing (the card owns the front).
pub fn cover_ended() {
    let plan = with(|l| {
        if blocked() {
            return Vec::new();
        }
        end_cover(l);
        settle(l)
    });
    carry_out(plan);
}

fn end_cover(l: &mut Live) {
    l.stack.uncover();
    l.dirty = true;
}

/// The person asked for this app window (a dock click): it is the top, and the shell stops
/// covering.
///
/// Every place that closes the Lens, a panel, the launcher, the switcher or the palette BECAUSE
/// something was chosen tells the stack the choice first (`windows::present` does, for every
/// window brought forward by title), or the close's `cover_ended` would put the old front app back
/// over the chosen one. Ignored for a window the stack does not hold.
pub fn app_brought_forward(id: u64) {
    with(|l| {
        if l.stack.contains(Key::App(id)) {
            l.chat_lender = l.beside_chat.then_some(id);
            l.stack.bring_to_top(Key::App(id));
        }
    });
}

/// The same, by the title the window is called. The shell's own window is not an app window.
pub fn chose_window(title: &str) {
    if crate::windows::is_shell_surface(title.trim()) {
        return;
    }
    if let Some(id) = app_id_of_title(title) {
        app_brought_forward(id);
    }
}

/// [`chose_window`] for one of several windows with the same title: the one that declares `declared`.
pub fn chose_one(title: &str, declared: &str) {
    let one = crate::toplevel_watch::windows().and_then(|all| all.into_iter().find(|w| w.title.trim() == title.trim() && w.app_id == declared));
    match one {
        Some(w) if !crate::windows::is_shell_surface(title.trim()) => app_brought_forward(w.id),
        _ => chose_window(title),
    }
}

/// The app window of this shell id (`notes`, `files` …), found in what the stream knows: no
/// subprocess. The launcher's choice reaches the stack before its close hook.
pub fn chose_app(app_id: &str) {
    let Some(windows) = crate::toplevel_watch::windows() else { return };
    let found = windows.into_iter().find(|w| {
        let id = crate::windows::shell_app_id(w.app_id.trim(), w.title.trim());
        id == app_id || crate::dock_model::dock_id(&id) == app_id
    });
    if let Some(w) = found.filter(|w| !crate::windows::is_shell_surface(w.title.trim())) {
        app_brought_forward(w.id);
    }
}

/// `titles` from the bottom of the stack to the top (windows the stack does not know first, in the
/// order given), so that presenting them in turn leaves the top one in front.
pub fn bottom_first(titles: Vec<String>) -> Vec<String> {
    let pos: Vec<(String, Option<usize>)> = titles
        .iter()
        .map(|t| {
            let at = app_id_of_title(t).and_then(|id| with(|l| position_of(l, id)));
            (t.clone(), at)
        })
        .collect();
    order_bottom_first(&pos)
}

fn position_of(l: &Live, id: u64) -> Option<usize> {
    l.stack.entries().iter().position(|(k, _)| *k == Key::App(id))
}

/// Stable: unknown (`None`) first, then by position in the stack.
fn order_bottom_first(titles: &[(String, Option<usize>)]) -> Vec<String> {
    let mut sorted = titles.to_vec();
    sorted.sort_by_key(|(_, at)| *at);
    sorted.into_iter().map(|(t, _)| t).collect()
}

/// The shell was raised on purpose (a card, the Lens, a click on the desktop): leave it on top
/// until the person acts.
pub fn shell_raised_on_purpose() {
    with(|l| {
        l.stack.cover();
        l.front = Compositor::Shell;
    });
}

/// The dock's click rule for an app window, from the stack. `None` while the compositor's stream
/// has not been seen, so the caller can fall back.
pub fn click_app(id: u64) -> Option<Click> {
    with(|l| (l.seen && l.stack.contains(Key::App(id))).then(|| l.stack.click(Key::App(id))))
}

/// The dock's click rule for a screen.
pub fn click_screen(screen: i32) -> Option<Click> {
    with(|l| l.stack.contains(Key::Screen(screen)).then(|| l.stack.click(Key::Screen(screen))))
}

/// Minimise only what the person can see: the stack says the entry is the top visible one AND the
/// compositor agrees that the window it names (the shell's for a screen) is in front. Where they
/// disagree (Pranab's step 1: a Terminal drawn over Settings while the stack says Settings) the
/// click brings the entry to the top instead. `followed` is whether the compositor's stream is
/// being read: when it is not, the stack's answer stands alone.
pub fn click_agreed(by_stack: Click, followed: bool, compositor_has_it_in_front: bool) -> Click {
    match by_stack {
        Click::Minimise if followed && !compositor_has_it_in_front => Click::BringToTop,
        other => other,
    }
}

/// What is in front, from the stack: `None` while the stream has not been seen.
pub fn front() -> Option<Option<Key>> {
    // Raised on purpose over the apps (a card, the Lens): the desktop is what is in front.
    with(|l| l.seen.then(|| if l.stack.covers() { None } else { l.stack.front() }))
}

/// Whether the shell is in front of every app window (a screen is on top, or nothing is visible),
/// from the stack. `None` while the stream has not been seen.
pub fn shell_in_front() -> Option<bool> {
    front().map(|f| !matches!(f, Some(Key::App(_))))
}

/// The title of the app window in front, from the stack.
pub fn front_app_title() -> Option<String> {
    match front()? {
        Some(Key::App(id)) => crate::toplevel_watch::windows()?.into_iter().find(|w| w.id == id).map(|w| w.title),
        _ => None,
    }
}

/// The dock id of what is in front (an app's, or a screen's name), from the stack. `None` outer:
/// not known; `None` inner: nothing is in front.
pub fn front_dock_id() -> Option<Option<String>> {
    Some(match front()? {
        Some(Key::App(id)) => {
            let w = crate::toplevel_watch::windows()?.into_iter().find(|w| w.id == id)?;
            let app = crate::windows::shell_app_id(w.app_id.trim(), w.title.trim());
            Some(crate::dock_model::dock_id(&app).to_string())
        }
        Some(Key::Screen(s)) => crate::control::screen_entry(s).map(|(n, _)| n.to_string()),
        None => None,
    })
}

/// A window of the stack as the compositor's id names it, by title.
pub fn app_id_of_title(title: &str) -> Option<u64> {
    crate::toplevel_watch::windows()?.into_iter().find(|w| w.title == title).map(|w| w.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: u64 = 1;
    const TERM: u64 = 2;

    /// The Terminal over Settings, then the dock's Apps button: the shell goes to the desktop and opens the launcher in one turn, and
    /// which of the two is heard first is up to Slint. The launcher came up under the Terminal, and the keys went there.
    #[test]
    fn a_panel_opened_as_a_screen_is_left_stays_over_the_app() {
        let mut live = Live::new();
        note_screen(&mut live, Some(7), true);
        take_stream(&mut live, &[(TERM, false)], Compositor::App(TERM), false);
        note_screen(&mut live, None, true); // `screen_noted`, from `raise_shell`
        live.stack.cover();
        live.front = Compositor::Shell;
        note_screen(&mut live, None, true); // the page change, heard after the raise
        take_stream(&mut live, &[(TERM, false)], Compositor::Shell, false);
        assert_eq!(settle_with(&mut live, false), (vec![], false));
        end_cover(&mut live);
        assert_eq!(due(&mut live, false).last(), Some(&Request::Activate(TERM)), "and the app is back when the panel closes");
    }

    #[test]
    fn toggling_chat_lends_the_keyboard_then_returns_it_to_the_same_app() {
        let mut live = Live::new();
        let apps = [(NOTES, false), (TERM, false)];
        take_stream(&mut live, &apps, Compositor::App(NOTES), false);
        live.stack.cover();
        live.set_chat(true);
        take_stream(&mut live, &apps, Compositor::Shell, false);
        assert_eq!(settle_with(&mut live, false), (vec![], false));
        live.set_chat(false);
        end_cover(&mut live);
        assert_eq!(due(&mut live, false).last(), Some(&Request::Activate(NOTES)));
    }

    #[test]
    fn an_app_opened_beside_chat_does_not_inherit_the_keyboard() {
        let mut live = Live::new();
        take_stream(&mut live, &[(NOTES, false)], Compositor::App(NOTES), false);
        live.chat_took_keys(Some(NOTES));
        take_stream(&mut live, &[(NOTES, false)], Compositor::Shell, false);
        take_stream(&mut live, &[(NOTES, false), (TERM, false)], Compositor::Shell, false);
        assert_eq!(settle_with(&mut live, false), (vec![], false));
        live.set_chat(false);
        end_cover(&mut live);
        assert_eq!(due(&mut live, false).last(), Some(&Request::Activate(NOTES)));
    }

    #[test]
    fn returning_the_keys_respects_close_minimise_and_switching_apps() {
        for (apps, front) in [
            (vec![(TERM, false)], Compositor::Shell),
            (vec![(NOTES, true), (TERM, false)], Compositor::Shell),
            (vec![(NOTES, false), (TERM, false)], Compositor::App(TERM)),
        ] {
            let mut live = Live::new();
            take_stream(&mut live, &[(NOTES, false)], Compositor::App(NOTES), false);
            live.chat_took_keys(Some(NOTES));
            take_stream(&mut live, &apps, front, false);
            live.set_chat(false);
            end_cover(&mut live);
            assert_eq!(due(&mut live, false).last(), Some(&Request::Activate(TERM)));
        }
    }

    #[test]
    fn a_click_into_the_app_and_back_still_returns_keys_to_the_last_focused_app() {
        for last in [NOTES, TERM] {
            let mut live = Live::new();
            let apps = [(NOTES, false), (TERM, false)];
            take_stream(&mut live, &apps, Compositor::App(NOTES), false);
            live.chat_took_keys(Some(NOTES));
            take_stream(&mut live, &apps, Compositor::Shell, false);
            take_stream(&mut live, &apps, Compositor::App(last), false);
            take_stream(&mut live, &apps, Compositor::Shell, false);
            // A mind opens a third window while the person is typing again.
            take_stream(&mut live, &[(NOTES, false), (TERM, false), (3, false)], Compositor::Shell, false);
            assert_eq!(settle_with(&mut live, false), (vec![], false));
            live.set_chat(false);
            end_cover(&mut live);
            assert_eq!(due(&mut live, false).last(), Some(&Request::Activate(last)));
        }
    }

    #[test]
    fn a_second_chat_launch_does_not_take_the_keys_even_after_clicking_back() {
        for first_open in [false, true] {
            for click_back in [false, true] {
                let mut l = Live::new();
                if first_open {
                    take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
                }
                l.stack.cover();
                l.beside_chat = true;
                take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
                l.stack.bring_to_top(Key::App(NOTES));
                if click_back {
                    take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
                    take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
                }
                take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::Shell, false);
                assert_eq!(settle_with(&mut l, false), (vec![], false));
                assert_eq!(on_turn(&mut l, &[Request::Activate(TERM)], false), Turn::Skip);
                l.set_chat(false);
                end_cover(&mut l);
                assert!(due(&mut l, false).iter().any(|r| matches!(r, Request::Activate(_))));
            }
        }
    }

    #[test]
    fn a_screen_opening_as_chat_closes_is_raised_once_even_with_the_keyboard() {
        for close_first in [true, false] {
            let mut l = Live::new();
            l.stack.cover();
            l.set_chat(true);
            take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
            if close_first { l.set_chat(false); }
            note_screen(&mut l, Some(7), true);
            let mut requests = due(&mut l, false);
            if !close_first { l.set_chat(false); }
            end_cover(&mut l);
            requests.extend(due(&mut l, false));
            assert_eq!(requests.iter().filter(|r| **r == Request::RaiseShell).count(), 1);
            assert!(l.restack_chat);
            assert_eq!(on_turn(&mut l, &requests, false), Turn::Run);
            assert!(!l.restack_chat);
            assert_eq!(settle_with(&mut l, false), (vec![], false));
        }
    }

    #[test]
    fn the_latest_screen_keeps_the_raise_if_the_first_was_superseded() {
        let mut l = Live::new();
        l.set_chat(true);
        take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
        l.set_chat(false);
        note_screen(&mut l, Some(7), true);
        end_cover(&mut l);
        let first = due(&mut l, false);
        assert!(first.contains(&Request::RaiseShell));
        note_screen(&mut l, Some(8), true);
        assert_eq!(on_turn(&mut l, &first, false), Turn::Replan(Vec::new(), true));
        assert!(l.restack_chat);
        l.gate = Gate::default(); // let the hold expire
        let next = due(&mut l, false);
        assert!(next.contains(&Request::ShowScreen(8)) && next.contains(&Request::RaiseShell));
        assert_eq!(on_turn(&mut l, &next, false), Turn::Run);
        assert!(!l.restack_chat);
    }

    /// The compositor's batch after Settings (screen 7) was put away with Notes open: Notes is
    /// minimised-not, the shell is in front, and the stack has just lost its front screen.
    fn live_with_notes() -> Live {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        note_screen(&mut l, Some(7), true);
        l
    }

    #[test]
    fn a_screen_put_away_asks_for_the_apps_once_and_a_refused_activation_does_not_repeat() {
        let mut l = live_with_notes();
        l.front = Compositor::Shell;
        note_screen(&mut l, None, true);
        assert_eq!(due(&mut l, false), [Request::ShowDesktop, Request::Activate(NOTES)]);
        // The compositor refused: the shell is still in front, and every later event says so.
        for _ in 0..5 {
            take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
            assert!(due(&mut l, false).is_empty(), "a plan taken is not asked for again");
        }
    }

    /// labwc says a focus change as: the old window deactivated (nothing activated), then the new
    /// one activated. The gap is not a front, and the new front is what the person chose.
    #[test]
    fn deactivate_gap_activate_asks_for_nothing() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(NOTES), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::Unknown, false);
        assert!(due(&mut l, false).is_empty(), "the gap");
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        assert!(due(&mut l, false).is_empty(), "the person clicked the Terminal: the stack learns it");
        assert_eq!(l.stack.front(), Some(Key::App(TERM)));
    }

    /// A click on the dock or the bar activates the shell and changes nothing in the stack.
    #[test]
    fn the_shell_activated_by_a_click_on_the_dock_asks_for_nothing() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
        assert!(due(&mut l, false).is_empty());
    }

    /// The front app is minimised and labwc hands the focus to the shell: the next one comes up.
    #[test]
    fn minimising_the_front_app_brings_the_next_one_forward() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, false);
        assert_eq!(due(&mut l, false), [Request::ShowDesktop, Request::Activate(NOTES)]);
    }

    /// While a card waits the stack asks for nothing, whatever a program does to its own windows,
    /// and the cover is not lifted by a window taking focus.
    #[test]
    fn a_waiting_card_is_never_covered_by_the_stack() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        l.stack.cover();
        l.front = Compositor::Shell;
        // A program maps a window that takes focus, then minimises it, then closes it.
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), true);
        assert!(l.stack.covers(), "the mark stays while a card waits");
        assert!(due(&mut l, true).is_empty());
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, true);
        assert!(due(&mut l, true).is_empty());
        take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, true);
        assert!(due(&mut l, true).is_empty(), "nothing is asked while the card waits");
        // Answered: the next focus on an app is the person's.
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        assert!(!l.stack.covers());
    }

    /// Two different plans cannot alternate past the gate.
    #[test]
    fn a_second_plan_inside_the_hold_waits() {
        const WEATHER: u64 = 3;
        let mut l = Live::new();
        let all = |notes, term| [(WEATHER, false), (NOTES, notes), (TERM, term)];
        take_stream(&mut l, &all(false, false), Compositor::App(TERM), false);
        take_stream(&mut l, &all(false, true), Compositor::Shell, false);
        assert_eq!(due(&mut l, false).len(), 3, "the first goes: the desktop, Weather, Notes");
        // Notes is put away next, inside the hold: Weather is what must show, and the plan waits.
        take_stream(&mut l, &all(true, true), Compositor::Shell, false);
        assert!(l.dirty);
        assert!(due(&mut l, false).is_empty(), "the second is held back, and stays due");
        assert!(l.dirty);
    }

    #[test]
    fn nothing_is_asked_off_the_desktop_and_its_windows() {
        let mut l = Live::new();
        l.applies = false;
        l.dirty = true;
        l.front = Compositor::Shell;
        l.stack.sync_apps(&[(NOTES, false)]);
        assert!(due(&mut l, false).is_empty(), "a lock screen is not covered by the stack");
    }

    /// Round 2 (VM 541): Settings is shown, Notes is clicked and gets the focus. The dock refreshes
    /// and reads "the shell shows Settings" again. That reading is not a new request for Settings.
    #[test]
    fn reading_the_same_screen_again_does_not_put_it_over_the_app_just_clicked() {
        let mut l = live_with_notes();
        take_stream(&mut l, &[(NOTES, false)], Compositor::Shell, false);
        l.stack.bring_to_top(Key::App(NOTES));
        l.front = Compositor::App(NOTES);
        note_screen(&mut l, Some(7), true);
        assert_eq!(l.stack.front(), Some(Key::App(NOTES)));
        assert!(due(&mut l, false).is_empty());
    }

    #[test]
    fn the_click_rule_never_minimises_what_the_compositor_does_not_have_in_front() {
        // The stack says Settings is in front; a Terminal is drawn over it.
        assert_eq!(click_agreed(Click::Minimise, true, false), Click::BringToTop);
        assert_eq!(click_agreed(Click::Minimise, true, true), Click::Minimise);
        assert_eq!(click_agreed(Click::BringToTop, true, true), Click::BringToTop);
        assert_eq!(click_agreed(Click::Minimise, false, false), Click::Minimise, "stream not followed");
    }

    /// The dock's order is the order things were opened, whatever is in front and however the
    /// window list is ordered for it (the front window leads that list).
    #[test]
    fn the_dock_order_changes_only_when_something_opens_or_closes() {
        use crate::dock_model::{self, LaunchOrder, Win};
        let win = |t: &str, a: &str| Win { title: t.into(), app_id: a.into(), subtitle: String::new() };
        let all = [win("Notes", "notes"), win("Weather", "weather"), win("System Monitor", "sysmonitor")];
        let mut order = LaunchOrder::default();
        let ids = |wins: &[Win], front: &str, order: &mut LaunchOrder| -> Vec<String> {
            dock_model::entries(&[], wins, Some(front), order, |id, _| id.to_string()).iter().map(|e| e.app_id.clone()).collect()
        };
        let opened = ids(&all, "notes", &mut order);
        assert_eq!(opened.len(), 3);
        // Every front, with the front window leading the list as `window_items` leads it.
        for (i, front) in all.iter().enumerate() {
            let mut wins: Vec<Win> = all.to_vec();
            let lead = wins.remove(i);
            wins.insert(0, lead);
            assert_eq!(ids(&wins, &front.app_id, &mut order), opened, "front {}", front.title);
        }
        // Something closes: its entry goes and the rest keep their places.
        let rest: Vec<Win> = all.iter().filter(|w| w.app_id != "weather").cloned().collect();
        let after: Vec<String> = opened.iter().filter(|a| *a != "weather").cloned().collect();
        assert_eq!(ids(&rest, "notes", &mut order), after);
    }

    /// A waiting card with no `cover()` at all (the first raise for a card is `card_front`'s own
    /// focus request, which sets none): Notes and a Terminal are open, the shell is in front, the
    /// program minimises the Terminal. `blocked` alone keeps the stack quiet.
    #[test]
    fn a_waiting_card_alone_keeps_the_stack_quiet() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::Shell, true);
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, true);
        assert!(l.dirty, "the stack changed under the compositor");
        let mut waiting = Live::new();
        waiting.stack = l.stack.clone();
        waiting.front = l.front;
        waiting.dirty = true;
        assert!(due(&mut waiting, true).is_empty(), "a card waits: nothing is asked");
        // And the same state with no card WOULD ask: the guard is what keeps it quiet.
        assert!(!due(&mut l, false).is_empty());
    }

    /// One owner of the hand-back: what the stack owed while a card waited is not asked for after.
    #[test]
    fn what_was_owed_while_a_card_waited_is_not_asked_for_when_it_is_answered() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, true);
        assert!(l.dirty);
        assert!(due(&mut l, true).is_empty());
        assert!(!l.dirty, "dropped while blocked");
        assert!(due(&mut l, false).is_empty(), "answered, the front is the shell: no stale plan");
    }

    /// The Lens closes with Escape: the apps that were visible are visible again.
    #[test]
    fn closing_the_lens_puts_the_apps_back() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        l.stack.cover();
        l.front = Compositor::Shell;
        assert!(due(&mut l, false).is_empty(), "the Lens covers on purpose");
        end_cover(&mut l);
        assert_eq!(due(&mut l, false), [Request::ShowDesktop, Request::Activate(NOTES)]);
        // With a card waiting, closing the Lens leaves the front to the card.
        let mut c = Live::new();
        take_stream(&mut c, &[(NOTES, false)], Compositor::App(NOTES), false);
        c.stack.cover();
        c.front = Compositor::Shell;
        end_cover(&mut c);
        assert!(due(&mut c, true).is_empty());
    }

    /// Show desktop minimises everything: the stack takes it as one act, so labwc handing focus
    /// to the shell after the first window is not "the front went, bring the next one up".
    #[test]
    fn show_desktop_does_not_owe_the_next_window_a_raise() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        put_away(&mut l, &[NOTES, TERM]);
        // labwc: the Terminal is minimised first, and the shell takes the focus. Notes is not
        // minimised YET in this reading, and that is not the person restoring it.
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, false);
        assert!(!l.dirty, "nothing is visible, and the shell in front is right");
        assert!(due(&mut l, false).is_empty());
    }

    /// What a queued plan does when its turn comes.
    #[test]
    fn a_queued_plan_runs_is_skipped_or_planned_again_when_its_turn_comes() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, true)], Compositor::Shell, false);
        let first = due(&mut l, false);
        assert_eq!(first, [Request::ShowDesktop, Request::Activate(NOTES)]);
        assert_eq!(on_turn(&mut l, &first, false), Turn::Run, "nothing changed while it waited");
        assert_eq!(on_turn(&mut l, &first, true), Turn::Skip, "a card came up");
        // While it waited, the person chose the Terminal: the plan is stale and is planned again.
        l.stack.bring_to_top(Key::App(TERM));
        l.gate = Gate::default();
        match on_turn(&mut l, &first, false) {
            Turn::Replan(again, look) => {
                assert_eq!(again, [Request::ShowDesktop, Request::Activate(NOTES), Request::Activate(TERM)]);
                assert!(!look);
            }
            other => panic!("expected a replan, got {other:?}"),
        }
        // Too soon after that plan: held, still owed, and a look is wanted. No thread is spawned.
        l.stack.bring_to_top(Key::App(NOTES));
        assert_eq!(on_turn(&mut l, &first, false), Turn::Replan(Vec::new(), true));
        assert!(l.dirty);
    }

    /// `carry_out` decides through `on_turn`, not by its own test.
    #[test]
    fn carry_out_asks_on_turn() {
        let src = include_str!("window_stack_live.rs");
        let body = &src[src.find("fn carry_out").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("on_turn("));
    }

    /// C1: Alt+Tab chose the Terminal while Notes was in front and the shell covered both. The
    /// close hook's `cover_ended` must not put Notes back over it.
    #[test]
    fn the_window_chosen_before_the_overlay_closes_ends_on_top() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(NOTES), false);
        l.stack.cover();
        l.front = Compositor::Shell;
        l.stack.bring_to_top(Key::App(TERM)); // what `app_brought_forward` does for the choice
        end_cover(&mut l);
        let plan = due(&mut l, false);
        assert_eq!(plan.last(), Some(&Request::Activate(TERM)), "{plan:?}");
        assert!(!plan.contains(&Request::RaiseShell));
    }

    /// The switcher tells the stack which window was chosen before it activates it, and before the
    /// card is put away; `windows::present` does the same for every window raised by title.
    #[test]
    fn every_choice_tells_the_stack_before_the_overlay_closes() {
        let sw = include_str!("control_switcher.rs");
        let body = &sw[sw.find("fn switch_to").unwrap()..];
        let tell = body.find("app_brought_forward").expect("switch_to tells the stack");
        assert!(tell < body.find("activate_cell(chosen)").unwrap());
        assert!(tell < body.find("republish(").unwrap());
        let win = include_str!("windows.rs");
        let present = &win[win.find("pub fn present(title").unwrap()..];
        let present = &present[..present.find("\n}\n").unwrap()];
        assert!(present.contains("chose_window("));
        let open = include_str!("wire/already_open.rs");
        let focus = &open[open.find("pub(crate) fn focus_or_start").unwrap()..];
        assert!(
            focus.find("chose_app(").expect("the launcher tells the stack") < focus.find("thread::Builder").unwrap(),
            "before the worker is spawned, on the UI thread"
        );
    }

    /// Show desktop could not minimise Terminal: it is shown again in the stack and the compositor
    /// is believed about it.
    #[test]
    fn a_window_the_compositor_refused_to_minimise_is_not_held_as_minimised() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false), (TERM, false)], Compositor::App(TERM), false);
        put_away(&mut l, &[NOTES, TERM]);
        assert_eq!(l.stack.front(), None);
        unput(&mut l, &[TERM]);
        assert_eq!(l.stack.front(), Some(Key::App(TERM)));
        assert!(!l.putting_away.iter().any(|(id, _)| *id == TERM));
        // The compositor still says Terminal is not minimised, and that stands.
        take_stream(&mut l, &[(NOTES, true), (TERM, false)], Compositor::App(TERM), false);
        assert_eq!(l.stack.front(), Some(Key::App(TERM)));
    }

    /// Fault A: three apps, C in front. Show desktop puts them away (the one in front first) and
    /// the second press restores them: bottom first, so C is in front and the order is A, B, C.
    #[test]
    fn a_restore_goes_from_the_bottom_of_the_stack_to_the_top() {
        const A: u64 = 10;
        const B: u64 = 11;
        const C: u64 = 12;
        let mut l = Live::new();
        take_stream(&mut l, &[(A, false), (B, false), (C, false)], Compositor::App(C), false);
        let titles = vec!["C".to_string(), "B".to_string(), "A".to_string(), "Stranger".to_string()];
        let ids = [("A", A), ("B", B), ("C", C)];
        let pos: Vec<(String, Option<usize>)> = titles
            .iter()
            .map(|t| (t.clone(), ids.iter().find(|(n, _)| n == t).and_then(|(_, id)| position_of(&l, *id))))
            .collect();
        let order = order_bottom_first(&pos);
        assert_eq!(order, ["Stranger", "A", "B", "C"], "unknown first, then bottom to top");
        // Presenting them in that order, each to the top in turn, ends with C in front.
        for t in &order {
            if let Some((_, id)) = ids.iter().find(|(n, _)| n == t) {
                l.stack.bring_to_top(Key::App(*id));
            }
        }
        let stack: Vec<Key> = l.stack.entries().iter().map(|(k, _)| *k).collect();
        assert_eq!(stack, [Key::App(A), Key::App(B), Key::App(C)]);
        assert_eq!(l.stack.front(), Some(Key::App(C)));
    }

    /// The close hook runs one turn after the close, so a handler that closes the Lens and shows a
    /// screen in the same turn has fed the screen first and no app is asked for.
    #[test]
    fn a_close_followed_by_a_screen_in_the_same_turn_asks_for_no_app() {
        let mut l = Live::new();
        take_stream(&mut l, &[(NOTES, false)], Compositor::App(NOTES), false);
        l.stack.cover();
        l.front = Compositor::Shell;
        // The handler's turn: the screen is fed, then the deferred close hook runs.
        note_screen(&mut l, Some(7), true);
        end_cover(&mut l);
        let plan = due(&mut l, false);
        assert!(!plan.iter().any(|r| matches!(r, Request::Activate(_))), "{plan:?}");
        // The other order is why the hook is deferred: the apps come up first.
        let mut m = Live::new();
        take_stream(&mut m, &[(NOTES, false)], Compositor::App(NOTES), false);
        m.stack.cover();
        m.front = Compositor::Shell;
        end_cover(&mut m);
        assert!(due(&mut m, false).iter().any(|r| matches!(r, Request::Activate(_))));
    }
}
