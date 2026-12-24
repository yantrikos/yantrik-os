//! The direct lane in the shell (#1931): a plain command typed in the Lens is done with no AI, by
//! `yantrik-say`, or it goes to the mind exactly as it always did.
//!
//! **Silence before a wrong act.** Every decision that can be a pure function is in the crate
//! (`yantrik_say::lane`: who may be asked, the 300 ms reading, the roads, the steps in order, the
//! words of the line, which line may be undone, who holds the sentence) and tested there. This file
//! reads the machine for the crate (`ShellWorld`), does the steps as the person's own press does
//! them (`ShellDoer`) and puts the line in the conversation. It decides nothing of its own.
//!
//! * Asked only for words the person typed (`typed`), with the switch on, no files handed over.
//! * It works in Private mode: no mind is asked. Nothing of a line is written anywhere but the Lens
//!   transcript (never `now_line`, the hand-over or memory), in either mode.
//! * Reading is off the UI thread and over `READING_BUDGET`, the sentence goes to the mind. The
//!   `Claim` makes it one or the other: once an act has started it is never also sent to a mind.
//! * Do Not Disturb and dark mode are the Settings toggles' own presses, never `app.act`, so no card
//!   is raised and no grade is touched. Moving an event is not here (`World::may_move_events` stays
//!   false: the next step).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use chrono::{Days, Local, NaiveDateTime};
use slint::{ComponentHandle, Model, VecModel};
use yantrik_companion::calendar::backend::{CalendarBackend, ServiceCalendar};
use yantrik_ipc_contracts::calendar::EventsParams;
use yantrik_say::lane::{self, Claim, Doer, LastLine, Road, Source, Verdict, READING_BUDGET};
use yantrik_say::{library, Event, Step, World};

use crate::{streaming, App, MessageData};

/// What a line's "Undo" carries as the message's `run`: a reserved value, never a run id (a mind's
/// stream cannot set it: `streaming`).
pub const UNDO_LINK: &str = "say:undo";

/// How long after the reading budget the shell waits for the worker before it gives the sentence to
/// the mind itself. Only a worker that is stuck gets here: the reading gives up at the budget.
const GRACE: Duration = Duration::from_millis(400);

/// How long an app has to show its window once it is asked to open.
const WINDOW_WITHIN: Duration = Duration::from_secs(8);

thread_local! {
    /// Which line may be undone: by its row, on the UI thread, which owns the transcript.
    static LAST: RefCell<LastLine> = RefCell::new(LastLine::default());
}

/// What the worker tells the UI thread.
enum Msg {
    /// For the mind, as if the lane did not exist.
    ToMind,
    /// The line to show under the person's words, and what undoes it.
    Line { text: String, undo: Option<Step> },
}

/// Take the sentence if it is this lane's. `false`: nothing was started, go on to the mind now.
/// `true`: the lane has it, and `hand_over` is called on the UI thread, once, if it turns out to be
/// the mind's after all.
pub fn take(
    ui_weak: &slint::Weak<App>,
    streams: &streaming::Streams,
    text: &str,
    words: Option<&str>,
    typed: bool,
    hand_over: impl FnOnce() + 'static,
) -> bool {
    let source = Source {
        typed,
        switch_on: crate::wire::settings::plain_commands(),
        attachments: crate::picker::files_waiting(),
        // The Lens has no way to pick a window for a message in this tree; the crate asks all the same.
        picked_window: false,
    };
    if !lane::may_ask(&source) || !lane::could_be(text, Local::now().naive_local()) {
        return false;
    }
    let claim = Claim::new();
    let (tx, rx) = mpsc::channel::<Msg>();
    let (said, weak, held) = (text.to_string(), ui_weak.clone(), claim.clone());
    let spawned = std::thread::Builder::new().name("yos-say".into()).spawn(move || work(&said, weak, &held, &tx));
    if spawned.is_err() {
        return false;
    }
    let hand_over: Rc<RefCell<Option<Box<dyn FnOnce()>>>> = Rc::new(RefCell::new(Some(Box::new(hand_over))));
    let to_mind = {
        let (hand_over, claim) = (hand_over.clone(), claim.clone());
        move || {
            // The mind takes it only if the lane has not started to show or do anything.
            if claim.mind() {
                if let Some(f) = hand_over.borrow_mut().take() {
                    f();
                }
                true
            } else {
                false
            }
        }
    };
    let (asked, ui, line_to_mind) = (words.map(str::to_string), ui_weak.clone(), to_mind.clone());
    let (tick_to_mind, gone_to_mind, gone_ui, gone_asked) = (to_mind.clone(), to_mind, ui_weak.clone(), words.map(str::to_string));
    streaming::wait_for(
        streams,
        rx,
        move |m| match m {
            Msg::ToMind => {
                line_to_mind();
                true
            }
            Msg::Line { text, undo } => {
                show(&ui, asked.as_deref(), &text, undo);
                true
            }
        },
        move |waited| waited > READING_BUDGET + GRACE && tick_to_mind(),
        move || {
            // The worker ended without a word. If it had not started anything the mind has it;
            // if it had, say that it stopped.
            if !gone_to_mind() {
                show(&gone_ui, gone_asked.as_deref(), "Not done: the desktop stopped while doing that.", None);
            }
        },
    );
    true
}

/// The worker: read, decide, and (only after the lane holds the sentence) do.
fn work(said: &str, ui: slint::Weak<App>, claim: &Claim, tx: &mpsc::Sender<Msg>) {
    match lane::read(said, Arc::new(ShellWorld), READING_BUDGET) {
        Verdict::ToMind => {
            let _ = tx.send(Msg::ToMind);
        }
        Verdict::Ask(question) => {
            if claim.act() {
                let _ = tx.send(Msg::Line { text: question, undo: None });
            }
        }
        Verdict::Say(reading) => {
            if claim.act() {
                let text = lane::line(&lane::Outcome::Done { said: reading });
                let _ = tx.send(Msg::Line { text, undo: None });
            }
        }
        Verdict::Do(plan) => {
            // The shell gave up waiting a moment ago: the mind has the sentence, nothing is done.
            if !claim.act() {
                return;
            }
            let outcome = lane::run(&plan, &ShellDoer { ui });
            let undo = lane::undo_for(&plan, &outcome);
            tracing::info!(steps = plan.steps.len(), done = matches!(outcome, lane::Outcome::Done { .. }), "plain command done with no AI");
            let _ = tx.send(Msg::Line { text: lane::line(&outcome), undo });
        }
    }
}

/// Put the person's words and the line under them in the conversation, with "Undo" on the line when
/// there is one.
fn show(ui_weak: &slint::Weak<App>, asked: Option<&str>, text: &str, undo: Option<Step>) {
    let link = if undo.is_some() { UNDO_LINK } else { "" };
    strip_stale_undo(ui_weak);
    streaming::offer(ui_weak, asked, text, link);
    if let Some(ui) = ui_weak.upgrade() {
        let row = ui.get_messages().row_count().saturating_sub(1) as u64;
        LAST.with(|l| l.borrow_mut().line_added(row, undo));
    }
}

/// An "Undo" is for the last line only: the one before it loses its button.
fn strip_stale_undo(ui_weak: &slint::Weak<App>) {
    let Some(ui) = ui_weak.upgrade() else { return };
    let messages = ui.get_messages();
    let Some(model) = messages.as_any().downcast_ref::<VecModel<MessageData>>() else { return };
    for i in 0..model.row_count() {
        if let Some(mut row) = model.row_data(i) {
            if row.run == UNDO_LINK {
                row.run = "".into();
                model.set_row_data(i, row);
            }
        }
    }
}

/// The "Undo" press on a line.
pub fn wire(ui: &App) {
    let weak = ui.as_weak();
    ui.on_say_undo(move || {
        let Some(ui) = weak.upgrade() else { return };
        let last = ui.get_messages().row_count().saturating_sub(1) as u64;
        // Only the line that is still the last one: `take` gives it up once, for that row alone.
        let step = LAST.with(|l| l.borrow_mut().take(last));
        strip_stale_undo(&weak);
        let Some(step) = step else { return };
        let ui_weak = weak.clone();
        let _ = std::thread::Builder::new().name("yos-say-undo".into()).spawn(move || {
            let said = match (ShellDoer { ui: ui_weak.clone() }).step(&step) {
                Ok(_) => format!("Undone. \u{00b7} {}", lane::NO_AI_USED),
                Err(why) => format!("Not undone: {}. \u{00b7} {}", why.trim().trim_end_matches('.'), lane::NO_AI_USED),
            };
            let _ = ui_weak.upgrade_in_event_loop(move |ui| show(&ui.as_weak(), None, &said, None));
        });
    });
}

// ── Reading the machine ─────────────────────────────────────────────

/// The machine as it is now. Read on the worker, never the UI thread; each list is whole or `None`.
/// `may_move_events` is left at the crate's default, off: the move of an event is the next step's.
struct ShellWorld;

impl World for ShellWorld {
    fn now(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }

    /// The names the dock opens, only those this machine can open.
    fn apps(&self) -> Option<Vec<(String, String)>> {
        let installed = crate::apps::Catalogue::shared().get();
        let ids = crate::wire::dock::launchable_app_ids(&installed);
        (!ids.is_empty()).then(|| ids.into_iter().map(|id| { let label = lane::app_label(&id); (id, label) }).collect())
    }

    /// The shell's own list of windows, read fresh.
    fn windows(&self) -> Option<Vec<String>> {
        Some(crate::windows::list_windows().into_iter().map(|w| w.title).collect())
    }

    /// From the library's own files, as the agenda reads them, not `describe notes` (which stops at 100).
    fn notes(&self) -> Option<Vec<String>> {
        Some(library::library(&crate::agenda_tick::notes_dir())?.into_iter().map(|n| n.title).collect())
    }

    fn note_text(&self, title: &str) -> Option<String> {
        let mut with: Vec<_> = library::library(&crate::agenda_tick::notes_dir())?.into_iter().filter(|n| n.title == title).collect();
        if with.len() != 1 {
            return None;
        }
        with.remove(0).text()
    }

    /// The calendar service, today to 60 days on, with ids. One entry that cannot be read: `None`.
    fn events(&self) -> Option<Vec<Event>> {
        let today = Local::now().date_naive();
        let params = EventsParams { start_date: today.to_string(), end_date: today.checked_add_days(Days::new(60))?.to_string() };
        let rows: Vec<library::Row> = ServiceCalendar
            .list(&params)
            .ok()?
            .into_iter()
            .map(|e| library::Row {
                id: e.id,
                title: e.title,
                start: e.start,
                end: e.end,
                all_day: e.is_all_day,
                recurrence: e.recurrence,
                attendees: e.attendees.len(),
                remote: e.remote_id.is_some(),
            })
            .collect();
        library::events_from(&rows, &|s| chrono::DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Local).naive_local()))
    }

    fn volume(&self) -> Option<i64> {
        yantrik_os::audio::read().map(|a| i64::from(a.volume_pct))
    }
}

// ── Doing the steps ─────────────────────────────────────────────────

/// Run `f` on the UI thread and bring its answer back to this one.
fn on_ui<T: Send + 'static>(ui: &slint::Weak<App>, f: impl FnOnce(&App) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    ui.upgrade_in_event_loop(move |ui| {
        let _ = tx.send(f(&ui));
    })
    .map_err(|_| "the desktop is not answering".to_string())?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "the desktop did not answer in time".to_string())?
}

/// The steps, as the person's own press does each. A step is `Ok` only once it has settled.
struct ShellDoer {
    ui: slint::Weak<App>,
}

impl Doer for ShellDoer {
    fn step(&self, step: &Step) -> Result<String, String> {
        match lane::route(step) {
            Road::Dock => self.open(step),
            Road::Shell => self.shell(step),
            Road::SettingsToggle => self.toggle(step),
            // As the shell, by `app.act`: the grade is the gate's, as for any press. No card is raised
            // here and none is avoided; a step that needs one fails and the line says so.
            Road::AppAct => self.app(step),
            Road::None => Err("that is not something I do without the mind".to_string()),
        }
    }
}

impl ShellDoer {
    fn arg(step: &Step, key: &str) -> Result<String, String> {
        step.args[key].as_str().map(str::to_string).ok_or_else(|| format!("`{key}` is missing"))
    }

    /// The dock's own launch, and then the window on the screen (#1928).
    fn open(&self, step: &Step) -> Result<String, String> {
        use crate::wire::dock::{self, Availability, Launch};
        let name = Self::arg(step, "name")?;
        let installed = crate::apps::Catalogue::shared().get();
        if dock::availability(&name, &installed) != Availability::Ready {
            return Err(format!("{} cannot be opened on this machine", lane::app_label(&name)));
        }
        crate::card_watch::hold_windows("open_app")?;
        let id = dock::launcher_id_in(&name, &installed);
        crate::running::clear_launch_failure(&id);
        let launch = name.clone();
        on_ui(&self.ui, move |ui| {
            ui.invoke_launch_app(launch.into());
            Ok(())
        })?;
        // The shell's own screens switch at once and have no window to wait for.
        if matches!(dock::route(&name), Some(Launch::Screen(_) | Launch::SettingsSection(_) | Launch::Editor | Launch::Launchpad)) {
            return Ok(String::new());
        }
        let until = Instant::now() + WINDOW_WITHIN;
        while Instant::now() < until {
            if crate::windows::list_windows().iter().any(|w| w.app_id == id) {
                return Ok(String::new());
            }
            if let Some(failed) = crate::running::last_launch_failure(&id) {
                let _ = failed;
                return Err(format!("{} did not start", lane::app_label(&name)));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(format!("{} did not come up on the screen", lane::app_label(&name)))
    }

    /// One act on an app as the shell. A closed app is opened the dock's way first (`open`), and the call
    /// is the ordinary one an app answers to every caller: its grade is the gate's, nothing here raises a
    /// card or avoids one. `Ok` only when the app accepted it. This lane acts; it never presses.
    fn app(&self, step: &Step) -> Result<String, String> {
        use yantrik_ipc_transport::{RpcServer, SyncRpcClient};
        let installed = crate::apps::Catalogue::shared().get();
        let (surface, _) = crate::wire::notifications::button_route(step.app, &installed).ok_or_else(|| "this desktop does not open that app".to_string())?;
        let address = format!("app-{surface}");
        let up = || yantrik_app_runtime::service::is_up(&address);
        if !up() {
            self.open(&Step { app: "shell", action: "open_app", args: serde_json::json!({ "name": step.app }) })?;
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until && !up() {
                std::thread::sleep(Duration::from_millis(150));
            }
            if !up() {
                return Err(format!("{} did not open in time", lane::app_label(step.app)));
            }
        }
        SyncRpcClient::clear_breaker(&RpcServer::default_address(&address));
        let client = SyncRpcClient::for_service(&address).with_timeout(Duration::from_secs(30));
        if step.app == "notes" {
            // Notes reads its library after its socket is up, and refuses a call until then.
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until && !client.call("app.describe", serde_json::json!({})).is_ok_and(|d| d["state"]["library_ready"].as_bool().unwrap_or(false)) {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let call = |action: &str, args: &serde_json::Value| client.call("app.act", serde_json::json!({ "action": action, "args": args })).map_err(|e| e.message);
        let mut reply = call(step.action, &step.args);
        if step.action == "open_note" && matches!(&reply, Err(why) if why.contains("No note is called")) {
            // A note made since Notes read its library: read it again, once.
            let _ = call("reload", &serde_json::json!({}));
            reply = call(step.action, &step.args);
        }
        match reply {
            Ok(v) if v["accepted"].as_bool().unwrap_or(true) => Ok(String::new()),
            Ok(_) => Err("the app did not accept it".to_string()),
            Err(why) => Err(why),
        }
    }

    /// The shell's own state: the levels, the windows, the lock.
    fn shell(&self, step: &Step) -> Result<String, String> {
        use crate::control_levels::{self as levels, Machine};
        match step.action {
            "set_volume" => levels::set_volume(&step.args, &Machine).map(|_| String::new()),
            "set_mute" => levels::set_mute(&step.args, &Machine).map(|_| String::new()),
            "set_brightness" => levels::set_brightness(&step.args, &Machine).map(|_| String::new()),
            "lock" => on_ui(&self.ui, |ui| {
                ui.invoke_lock_screen();
                Ok(String::new())
            }),
            "close_window" => {
                let want = Self::arg(step, "title")?;
                let title = crate::windows::window_to_close(&want, &crate::windows::addressable_titles())?;
                crate::windows::close(&title)?;
                // The request is the × and an app may answer with its own dialog: `done` is said only
                // when the window is gone.
                let until = Instant::now() + Duration::from_millis(2500);
                while Instant::now() < until {
                    if !crate::windows::list_windows().iter().any(|w| w.title == title) {
                        return Ok(String::new());
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                Err(format!("{title} is still open; it may be asking you to save first"))
            }
            "minimise_window" | "maximise_window" => {
                let want = Self::arg(step, "title")?;
                let title = crate::windows::window_named(&want, &crate::windows::addressable_titles())?;
                let asked = if step.action == "minimise_window" { crate::windows::minimise(&title) } else { crate::windows::maximise(&title) };
                asked.map(|_| String::new())
            }
            "focus_window" => {
                crate::card_watch::hold_windows("focus_window")?;
                let want = Self::arg(step, "title")?;
                let title = crate::windows::window_named(&want, &crate::windows::addressable_titles())?;
                on_ui(&self.ui, move |ui| {
                    ui.invoke_switch_window(title.into());
                    Ok(String::new())
                })
            }
            other => Err(format!("no way to do {other} here")),
        }
    }

    /// Do Not Disturb and dark: the Settings toggle's own press, as a click on the row makes it, and
    /// never `app.act`. Said only once the state read back is the one asked for.
    fn toggle(&self, step: &Step) -> Result<String, String> {
        match step.action {
            "set_do_not_disturb" => {
                let on = step.args["on"].as_bool().ok_or("`on` is missing")?;
                let now = on_ui(&self.ui, move |ui| {
                    if ui.get_dnd_mode() != on {
                        ui.invoke_toggle_dnd_mode();
                    }
                    Ok(ui.get_dnd_mode())
                })?;
                if now != on {
                    return Err("the Do Not Disturb switch did not move".to_string());
                }
                // The toggle drops its save's result; the same writer is asked again so a file that
                // cannot be written is a failure here and not a quiet one.
                crate::wire::settings::set_dnd_mode(on)?;
                Ok(String::new())
            }
            "set_dark_style" => {
                let dark = step.args["dark"].as_bool().ok_or("`dark` is missing")?;
                let now = on_ui(&self.ui, move |ui| {
                    if ui.get_settings_dark_mode() != dark {
                        ui.invoke_toggle_dark_mode();
                    }
                    Ok(ui.get_settings_dark_mode())
                })?;
                if now == dark { Ok(String::new()) } else { Err("the appearance did not change".to_string()) }
            }
            other => Err(format!("no way to do {other} here")),
        }
    }
}

#[cfg(test)]
mod tests {
    //! What cannot run without the shell is held to its source here, as the other wiring is.
    const SELF_SRC: &str = include_str!("say_lane.rs");

    /// The code above the tests, without its comments: what is said about a rule is not a use of it.
    fn code() -> String {
        let above = SELF_SRC.split("#[cfg(test)]").next().unwrap();
        above.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn the_two_toggles_are_the_settings_own_press_and_never_an_app_act() {
        let code = code();
        let toggle = code.split_once("fn toggle(").unwrap().1;
        assert!(toggle.contains("invoke_toggle_dnd_mode()") && toggle.contains("invoke_toggle_dark_mode()"));
        assert!(!toggle.contains("act_blocking") && !toggle.contains("app.act"));
    }

    #[test]
    fn nothing_here_moves_an_event_or_raises_a_card() {
        let code = code();
        assert!(!code.contains("fn may_move_events"), "the switch stays at the crate's default, off");
        assert!(!code.contains("update_event"));
        for forbidden in ["approval", "grant", "must_be_the_shell", "set_ceiling", "tool_permission"] {
            assert!(!code.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn a_line_goes_only_to_the_transcript() {
        let code = code();
        for forbidden in ["now_line", "handover", "memory", "bridge", "host()"] {
            assert!(!code.contains(forbidden), "{forbidden}: a line is shown, and told to nobody");
        }
    }

    #[test]
    fn every_road_the_crate_names_is_done_here() {
        let code = code();
        let doer = code.split_once("impl Doer for ShellDoer").unwrap().1;
        for road in ["Road::Dock", "Road::Shell", "Road::SettingsToggle", "Road::AppAct", "Road::None"] {
            assert!(doer.contains(road), "{road}");
        }
    }
}
