//! Settings → Minds → Initiative → "Start work from my mail" (#1864).
//!
//! The mail sense's switch for the person. The row goes through the same `Machine` as the control actions
//! (`control_mail_sense`): one path, one lock, and **no second copy of the state**: every draw reads the
//! status afresh (`control_mail_sense::row_status`) and every word is decided by one pure function of it
//! (`yantrik_shell_core::mail_sense_row::view`). What this file keeps is the visit's own, which is not the
//! switch: which sheet is up, the count the Off sheet was shown, what the last Off of this visit removed and
//! the last refusal. They are dropped when Settings is left.
//!
//! **The person's press is the consent.** The switch only asks for a sheet; the sheet's Turn on is the press
//! that changes anything, and it raises no approval card, in any mode, full bypass included
//! (`Machine::allow_pressed`). The switch and both sheet buttons are `pointer-only`. No control-surface action
//! presses this row: `allow_mail_sense` still asks and is still refused in full bypass.
//!
//! Nothing new at idle: the row is drawn by the sweep Settings already has (`initiative::refresh`), and only
//! while Settings is on screen. Off the screen it reads nothing, not the state file, not the accounts file.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Weak};
use yantrik_shell_core::mail_sense_row::{self as row, Press, Refusal, Sheet};

use crate::control_mail_sense::{self as mail, Machine};
use crate::{App, InitiativeState, MailSenseRowData};

/// The Settings screen's id (`app.slint`: `root.screen-closed(7)` on its close).
const SETTINGS_SCREEN: i32 = 7;

/// The visit's own. Not the switch: that is the Machine's.
#[derive(Default)]
struct Visit {
    sheet: Sheet,
    sheet_unseen: Option<usize>,
    removed: Option<usize>,
    refusal: Option<Refusal>,
    /// When the sheet was first drawn. A press within the guard of it, or after the shell came forward since,
    /// is not the person's answer to it.
    sheet_drawn: Option<Instant>,
}

static VISIT: Mutex<Visit> = Mutex::new(Visit { sheet: Sheet::None, sheet_unseen: None, removed: None, refusal: None, sheet_drawn: None });

/// When the unseen count was last asked for by a draw, so a count that cannot be made is not asked for again at
/// every sweep.
static COUNT_ASKED: Mutex<Option<Instant>> = Mutex::new(None);
const COUNT_ASK_EVERY: Duration = Duration::from_secs(10);

fn visit() -> std::sync::MutexGuard<'static, Visit> {
    VISIT.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The status the row is drawn from: the Machine's, with the visit's.
fn status() -> row::Status {
    let v = visit();
    row::Status { sheet: v.sheet, sheet_unseen: v.sheet_unseen, removed: v.removed, refusal: v.refusal.clone(), ..mail::row_status(now()) }
}

/// What Slint is handed: the view's words and flags, nothing else (no address, subject or title is in a view).
pub fn data(v: &row::View) -> MailSenseRowData {
    MailSenseRowData {
        title: v.title.into(),
        line: v.line.as_str().into(),
        extra: v.extra.as_str().into(),
        on: v.on,
        enabled: v.enabled,
        sheet_open: v.sheet != Sheet::None,
        sheet_text: v.sheet_text.as_str().into(),
        confirm: v.confirm.into(),
        cancel: v.cancel.into(),
    }
}

/// A sheet is only up for the state it asks about: a Turn on sheet while it is off, a Turn off sheet while it
/// is on or cannot be read. Anything else closes it.
fn sheet_fits(sheet: Sheet, s: &row::Status) -> bool {
    match sheet {
        Sheet::None => true,
        Sheet::TurnOn => s.readable && s.switch == row::Switch::Off && !s.cleanup_pending,
        // Off can always be pressed: also for a turning on or off that nothing is doing (the row says so).
        Sheet::TurnOff => !s.readable || s.switch != row::Switch::Off,
    }
}

/// The shell came forward (or a card was drawn) after `drawn`.
fn raised_since(drawn: Option<Instant>) -> bool {
    match (crate::card_watch::raised_at(), drawn) {
        (Some(raised), Some(drawn)) => raised > drawn,
        _ => false,
    }
}

fn redraw(weak: &Weak<App>) {
    let _ = weak.upgrade_in_event_loop(|ui| refresh(&ui));
}

pub fn wire(ui: &App) {
    let state = ui.global::<InitiativeState>();
    let weak = ui.as_weak();
    state.on_mail_sense_switch(move || open_sheet(&weak));
    let weak = ui.as_weak();
    state.on_mail_sense_cancel(move || {
        {
            let mut v = visit();
            v.sheet = Sheet::None;
            v.sheet_drawn = None;
        }
        redraw(&weak);
    });
    let weak = ui.as_weak();
    state.on_mail_sense_confirm(move || confirm(&weak));
    refresh(ui);
}

/// The switch was pressed: it opens the sheet that is the question. It changes nothing.
fn open_sheet(weak: &Weak<App>) {
    let s = status();
    if s.sheet != Sheet::None || !row::view(&s).enabled {
        return;
    }
    if s.readable && s.switch == row::Switch::Off {
        {
            let mut v = visit();
            v.sheet = Sheet::TurnOn;
            v.refusal = None;
        }
        redraw(weak);
    } else if !s.readable || s.switch != row::Switch::Off {
        // The count is made by the worker (at most a second): off the UI thread, and the sheet is drawn with it,
        // or without a number when it could not be made.
        let weak = weak.clone();
        let _ = std::thread::Builder::new().name("mail-sense-count".into()).spawn(move || {
            let n = mail::unseen_now();
            {
                let mut v = visit();
                v.sheet = Sheet::TurnOff;
                v.sheet_unseen = n;
                v.refusal = None;
            }
            redraw(&weak);
        });
    }
}

/// The sheet's button. Turn on and Turn off are the person's press and nothing else's: the callback is reached only
/// by a `pointer-only` button.
fn confirm(weak: &Weak<App>) {
    // Turn on is the person's answer only if it is not a click meant for something else: the approval card's own
    // guard (`card_watch::just_raised`, the one that exists), and the same time after the sheet was drawn. A
    // shell that came forward since the sheet was drawn has closed it. Turn off needs no guard: Off is always
    // the person's to press.
    let (sheet, verdict) = {
        let mut v = visit();
        let verdict = match v.sheet {
            Sheet::TurnOn => row::turn_on_press(
                v.sheet_drawn.map(|at| at.elapsed()),
                raised_since(v.sheet_drawn),
                crate::card_watch::just_raised(),
                crate::card_watch::PRESS_GUARD,
            ),
            _ => Press::Take,
        };
        let sheet = v.sheet;
        if verdict != Press::Refuse {
            v.sheet = Sheet::None;
            v.sheet_drawn = None;
        }
        (sheet, verdict)
    };
    match verdict {
        Press::Refuse => {
            tracing::info!("ignored Turn on pressed right after the shell came forward or the sheet was drawn");
            return;
        }
        Press::Close => {
            redraw(weak);
            return;
        }
        Press::Take => {}
    }
    let later = weak.clone();
    let machine: &'static std::sync::Arc<Machine> = mail::machine();
    let _ = std::thread::Builder::new().name("mail-sense-press".into()).spawn(move || {
        match sheet {
            Sheet::None => {}
            Sheet::TurnOn => {
                let done = machine.allow_pressed(yantrik_ipc_contracts::mail_accounts_on_file::count());
                let mut v = visit();
                v.removed = None;
                v.refusal = done.err();
            }
            Sheet::TurnOff => {
                let done = machine.stop_counted();
                let mut v = visit();
                match done {
                    Ok(stopped) => {
                        v.removed = stopped.removed;
                        v.refusal = None;
                    }
                    Err(words) => v.refusal = Some(Refusal::Other(words)),
                }
            }
        }
        redraw(&later);
    });
    redraw(weak);
}

thread_local! {
    static DRAWN: std::cell::RefCell<Option<row::View>> = const { std::cell::RefCell::new(None) };
}

/// The notes not shown yet are counted by the worker (at most a second, off this thread) when the row is drawn On
/// and the last count is too old to say; never at idle (this is called by the sweep, and only while Settings is
/// shown), and not again for ten seconds whether or not it could be made.
fn ask_for_the_count(ui: &App, s: &row::Status) {
    if s.switch != row::Switch::On || s.cleanup_pending || s.unseen.is_some() {
        return;
    }
    {
        let mut asked = COUNT_ASKED.lock().unwrap_or_else(|e| e.into_inner());
        if asked.is_some_and(|at| at.elapsed() < COUNT_ASK_EVERY) {
            return;
        }
        *asked = Some(Instant::now());
    }
    let weak = ui.as_weak();
    let _ = std::thread::Builder::new().name("mail-sense-count".into()).spawn(move || {
        let _ = mail::unseen_now();
        redraw(&weak);
    });
}

/// Draw the row. Only while Settings is on screen: off it, the visit is dropped and nothing is read.
pub fn refresh(ui: &App) {
    if ui.get_current_screen() != SETTINGS_SCREEN {
        *visit() = Visit::default();
        DRAWN.with(|d| *d.borrow_mut() = None);
        return;
    }
    let mut s = status();
    // A sheet is the question for the state it was asked in, for as long as the shell is in front and has not come
    // forward since it was drawn: otherwise it closes (a click aimed elsewhere has nothing to land on).
    let front = crate::toplevel_watch::front_title();
    let left = s.sheet != Sheet::None
        && (!row::sheet_stays_open(front.as_deref(), crate::windows::SHELL_WINDOW_TITLE) || raised_since(visit().sheet_drawn));
    if left || !sheet_fits(s.sheet, &s) {
        let mut v = visit();
        v.sheet = Sheet::None;
        v.sheet_drawn = None;
        s.sheet = Sheet::None;
    } else if s.sheet != Sheet::None {
        // First drawn now (the view below is what puts it on screen).
        visit().sheet_drawn.get_or_insert_with(Instant::now);
    }
    ask_for_the_count(ui, &s);
    let view = row::view(&s);
    if DRAWN.with(|d| d.borrow().as_ref() == Some(&view)) {
        return;
    }
    ui.global::<InitiativeState>().set_mail_sense(data(&view));
    DRAWN.with(|d| *d.borrow_mut() = Some(view));
}

#[cfg(test)]
mod tests;
