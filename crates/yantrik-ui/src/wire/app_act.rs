//! One press carried out by an app, and what the app said about it.
//!
//! `forward_to_app` starts the app and calls its action, and logs the answer: right for a
//! notification button whose card is gone. A row on a card that was pressed has to say when the
//! app could not do it ("Not opened: ..."), so this one brings the app's answer back to the
//! line the press came from.
//!
//! Who may press is the compiler's to hold: see [`press_message`].

use std::time::{Duration, Instant};

use slint::ComponentHandle;

use yantrik_ipc_transport::SyncRpcClient;

use super::for_you::Say;
use super::meeting_brief::BriefMessage;
use super::notifications::button_route;
use crate::App;

/// How long a cold app has to open its socket.
const COLD_START: Duration = Duration::from_secs(5);
/// How long the app has to answer: a message is read from the mail server first.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// The method every ordinary press goes through: `app.act`, which an app refuses for an action it
/// declares `shell_only`, whoever asks.
const ACT: &str = "app.act";
/// The method for the one press only the shell makes (`app.press`, which an app runs for the shell
/// alone). It is spelled out here and nowhere else in the shell: only [`press_message`] sends it,
/// and that takes a `BriefMessage`, which only the meeting brief can make. So the companion's
/// `app_action`, a recipe, a notification button's relay and every other path that sends `app.act`
/// for someone else cannot reach a press (the scans in `press_scan` back the compiler).
const PRESS: &str = "app.press";

/// The key of an app's `describe` state that says its first read has landed, for an app that
/// answers a call before it (Notes reads its library after its socket is up, and refuses a call
/// while it does). Email handles it inside the app; an app not listed is asked at once.
fn ready_key(app: &str) -> Option<&'static str> {
    (app == "notes").then_some("library_ready")
}

/// Whether `describe` (an app's answer) says its first read has landed, by `key`.
fn is_ready(describe: &serde_json::Value, key: &str) -> bool {
    describe["state"][key].as_bool().unwrap_or(false)
}

/// What Notes says when no note in its library has the name. Notes reads its library when it
/// starts: a note made since (by the notes service, a seed, another program) is not in it until
/// the library is read again, so this answer is not yet "there is no such note".
const NO_SUCH_NOTE: &str = "No note is called";

/// Whether Notes answered `Ok` with a note other than the file `asked` for: Notes matches a file
/// name first and a title second, so a stale library can open a note titled like the file.
fn opened_another(asked: &str, reply: &Result<serde_json::Value, String>) -> bool {
    asked.ends_with(".md") && matches!(reply, Ok(v) if v["filename"].as_str().is_some_and(|f| f != asked))
}

/// Whether `reply` to `action` (asking for `asked`) on `app` says only that Notes' library may be
/// out of date: no note has the name, or another note opened in its place.
fn library_may_be_stale(app: &str, action: &str, asked: &str, reply: &Result<serde_json::Value, String>) -> bool {
    app == "notes"
        && action == "open_note"
        && (matches!(reply, Err(why) if why.contains(NO_SUCH_NOTE)) || opened_another(asked, reply))
}

/// What a press says on its line: nothing when the app did it, else why it did not.
pub fn said(reply: &Result<serde_json::Value, String>) -> String {
    match reply {
        Ok(v) if v["accepted"].as_bool().unwrap_or(true) => String::new(),
        Ok(_) => "Not opened: the app did not accept it.".to_string(),
        Err(why) => format!("Not opened: {}.", why.trim().trim_end_matches('.')),
    }
}

/// Ask `app` to do `action` with `args`, starting it if it is closed, and put its answer on the
/// line `key` names through `say`. Asked on a thread of its own, never the UI thread. Always
/// `app.act`: no caller can ask for a press through here.
pub fn act(ui: &App, app: &str, action: &str, args: serde_json::Value, key: &str, say: Say) {
    send(ui, app, ACT, action, args, key, say);
}

/// Press "open this message" in Email, as the shell, for a row of the meeting brief: the one
/// `app.press`. Email opens exactly the message `message` names and answers on the row's line.
pub fn press_message(ui: &App, message: &BriefMessage, key: &str, say: Say) {
    let args = serde_json::json!({ "account": message.account(), "folder": message.folder(), "message_id": message.id() });
    send(ui, "email", PRESS, "open_message_id", args, key, say);
}

/// One `app.act` as the shell, for the direct lane (#1931), and the app's answer waited for on this
/// thread (never the UI's). A closed app is started the way the dock starts it and left open. Always
/// `app.act`: an app refuses it for what it declares `shell_only`, and the grade of the action is the
/// gate's as for every other press. `Ok` only when the app accepted it.
pub fn act_blocking(app: &str, action: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let installed = crate::apps::Catalogue::shared().get();
    let (surface, opens_as) = button_route(app, &installed).ok_or_else(|| "this desktop does not open that app".to_string())?;
    let address = format!("app-{surface}");
    let opens_as = opens_as.ok_or_else(|| format!("{} is closed and cannot be started", titled(app)))?;
    let desk = Desk {
        is_up: &yantrik_app_runtime::service::is_up,
        ready: &ready_now,
        launch: &launch_on_ui_thread,
        wait: COLD_START,
        poll: Duration::from_millis(150),
    };
    match bring_up(&desk, &address, &surface, &opens_as) {
        Ok(()) => {}
        Err(NotUp::CannotStart) => return Err(format!("{} is closed and cannot be started", titled(app))),
        Err(NotUp::TooSlow) => return Err(format!("{} did not open in time", titled(app))),
    }
    SyncRpcClient::clear_breaker(&yantrik_ipc_transport::RpcServer::default_address(&address));
    let client = SyncRpcClient::for_service(&address).with_timeout(ANSWER_WITHIN);
    let press = || client.call(ACT, serde_json::json!({ "action": action, "args": args })).map_err(|e| e.message);
    let asked = args["title"].as_str().unwrap_or_default().to_string();
    let mut reply = press();
    if library_may_be_stale(&surface, action, &asked, &reply) {
        // Notes reads its library once: a note made since is not in it until it is read again.
        let _ = client.call(ACT, serde_json::json!({ "action": "reload", "args": {} }));
        reply = match press() {
            again if opened_another(&asked, &again) => Err("Notes opened another note".to_string()),
            again => again,
        };
    }
    let words = said(&reply);
    if words.is_empty() {
        reply
    } else {
        Err(words.trim_start_matches("Not opened: ").trim_end_matches('.').to_string())
    }
}

/// How long a take-back waits for the app it started to answer on its socket.
const TAKE_BACK_START: Duration = Duration::from_secs(10);

/// What the take-back path asks of the desktop: whether an app's service answers, whether it has
/// read what a press names, and how to start one. Real in [`press_blocking`]; fakes in the tests.
pub(crate) struct Desk<'a> {
    pub is_up: &'a dyn Fn(&str) -> bool,
    /// Whether the app at this surface is ready to be pressed (its first read has landed); asked
    /// only once it is up.
    pub ready: &'a dyn Fn(&str) -> bool,
    /// Start the app the dock way (`name` is the launcher's name for it). False when nothing
    /// could be asked to start it.
    pub launch: &'a dyn Fn(&str) -> bool,
    pub wait: Duration,
    pub poll: Duration,
}

/// How a worker thread asks the UI thread to launch an app: set once by [`attach`].
static LAUNCHER: std::sync::Mutex<Option<Box<dyn Fn(String) + Send>>> = std::sync::Mutex::new(None);

/// Give the take-back path the shell's window, so a worker can post a launch to the UI thread
/// (the dock's own launcher, `invoke_launch_app`). Called once, when the shell wires itself.
pub fn attach(ui: &App) {
    let weak = ui.as_weak();
    *LAUNCHER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move |name| {
        let _ = weak.upgrade_in_event_loop(move |ui| ui.invoke_launch_app(name.into()));
    }));
}

fn launch_on_ui_thread(name: &str) -> bool {
    match LAUNCHER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(launch) => {
            launch(name.to_string());
            true
        }
        None => false,
    }
}

/// Whether `surface` has read what a press names: asks `app.describe` for an app with a
/// [`ready_key`], and counts any other app as ready.
fn ready_now(surface: &str) -> bool {
    let Some(key) = ready_key(surface) else { return true };
    let address = format!("app-{surface}");
    SyncRpcClient::clear_breaker(&yantrik_ipc_transport::RpcServer::default_address(&address));
    SyncRpcClient::for_service(&address).call("app.describe", serde_json::json!({})).is_ok_and(|d| is_ready(&d, key))
}

/// "notes" -> "Notes".
fn titled(app: &str) -> String {
    let mut chars = app.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What a take-back says when the app it started did not answer in time.
fn did_not_open(app: &str) -> String {
    format!("{}{} did not open in time. Open it and press Take back again.", crate::receipts::NOT_PRESSED, titled(app))
}

/// Why [`bring_up`] did not get the app ready to be pressed.
enum NotUp {
    CannotStart,
    TooSlow,
}

/// Start the app (through `desk.launch`, with `opens_as` as the launcher's name) unless its service
/// is up, and wait until it is up and ready, all within `desk.wait`. The app stays open.
fn bring_up(desk: &Desk, address: &str, surface: &str, opens_as: &str) -> Result<(), NotUp> {
    let deadline = Instant::now() + desk.wait;
    if !(desk.is_up)(address) && !(desk.launch)(opens_as) {
        return Err(NotUp::CannotStart);
    }
    loop {
        if (desk.is_up)(address) && (desk.ready)(surface) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(NotUp::TooSlow);
        }
        std::thread::sleep(desk.poll);
    }
}

/// A receipt's take-back, pressed as the shell with `app.press`, and the app's reply waited for on this
/// thread (never the UI's). A closed app is started first, the way the dock starts it, and left open;
/// if it does not answer within [`TAKE_BACK_START`] nothing is pressed. Only `receipts::take_back`
/// calls this, with the action its own table names for what the app made.
pub fn press_blocking(press: &crate::receipts::TakeBack) -> Result<serde_json::Value, String> {
    let desk = Desk {
        is_up: &yantrik_app_runtime::service::is_up,
        ready: &ready_now,
        launch: &launch_on_ui_thread,
        wait: TAKE_BACK_START,
        poll: Duration::from_millis(150),
    };
    let installed = crate::apps::Catalogue::shared().get();
    let route = button_route(press.app(), &installed);
    press_with(press, route, &desk, &|address, binary, action, args| {
        SyncRpcClient::clear_breaker(&yantrik_ipc_transport::RpcServer::default_address(address));
        let client = SyncRpcClient::for_service(address).with_timeout(ANSWER_WITHIN).expecting_installed_helper(binary);
        client.call(PRESS, serde_json::json!({ "action": action, "args": args })).map_err(|e| e.message)
    })
}

/// [`press_blocking`] with what it gathers handed in (the app's route, the desktop, the call to the app), so a test needs nothing installed.
fn press_with(
    press: &crate::receipts::TakeBack,
    route: Option<(String, Option<String>)>,
    desk: &Desk,
    call: &dyn Fn(&str, &'static str, &str, &serde_json::Value) -> Result<serde_json::Value, String>,
) -> Result<serde_json::Value, String> {
    let (app, action, args) = (press.app(), press.action(), press.args());
    let not_pressed = |why: String| format!("{}{why}", crate::receipts::NOT_PRESSED);
    let (surface, opens_as) = route.ok_or_else(|| not_pressed("this desktop does not open that app.".into()))?;
    let address = format!("app-{surface}");
    let opens_as = opens_as.ok_or_else(|| not_pressed(format!("{app} is closed and cannot be started.")))?;
    match bring_up(desk, &address, &surface, &opens_as) {
        Ok(()) => {}
        Err(NotUp::CannotStart) => return Err(not_pressed(format!("{app} is closed and cannot be started."))),
        Err(NotUp::TooSlow) => return Err(did_not_open(app)),
    }
    // Only the installed program of that app may answer: the press carries the app's own key, and a confirmation
    // from another program of this account would be taken for the app's (the same check `record_made` makes).
    let binary = crate::receipts::program_of(app).ok_or_else(|| not_pressed("that app has no take-back.".into()))?;
    call(&address, binary, action, &args).map_err(|e| if e.contains("this answers ") { not_pressed(e) } else { e })
}

fn send(ui: &App, app: &str, method: &'static str, action: &str, args: serde_json::Value, key: &str, say: Say) {
    let installed = crate::apps::Catalogue::shared().get();
    let Some((surface, opens_as)) = button_route(app, &installed) else {
        say(ui, key, "Not opened: this desktop does not open that app.");
        return;
    };
    let address = format!("app-{surface}");
    if !yantrik_app_runtime::service::is_up(&address) {
        match opens_as {
            Some(name) => ui.invoke_launch_app(name.into()),
            None => {
                say(ui, key, "Not opened: that app is closed and cannot be started.");
                return;
            }
        }
    }
    let (weak, key, action) = (ui.as_weak(), key.to_string(), action.to_string());
    let _ = std::thread::Builder::new().name("yos-app-act".into()).spawn(move || {
        let deadline = Instant::now() + COLD_START;
        while Instant::now() < deadline && !yantrik_app_runtime::service::is_up(&address) {
            std::thread::sleep(Duration::from_millis(150));
        }
        let reply = if yantrik_app_runtime::service::is_up(&address) {
            SyncRpcClient::clear_breaker(&yantrik_ipc_transport::RpcServer::default_address(&address));
            let client = SyncRpcClient::for_service(&address).with_timeout(ANSWER_WITHIN);
            // A cold app is up before it has read what the press names; ask once it has, within
            // the same start-up allowance.
            if let Some(key) = ready_key(&surface) {
                while Instant::now() < deadline
                    && !client.call("app.describe", serde_json::json!({})).is_ok_and(|d| is_ready(&d, key))
                {
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
            let press = || client.call(method, serde_json::json!({ "action": action, "args": args })).map_err(|e| e.message);
            let asked = args["title"].as_str().unwrap_or_default().to_string();
            let reply = press();
            if library_may_be_stale(&surface, &action, &asked, &reply) {
                // Read the library again, once, and ask again: a note made while Notes was open.
                let _ = client.call(ACT, serde_json::json!({ "action": "reload", "args": {} }));
                match press() {
                    again if opened_another(&asked, &again) => Err("Notes opened another note".to_string()),
                    again => again,
                }
            } else {
                reply
            }
        } else {
            Err("the app did not open".to_string())
        };
        let words = said(&reply);
        let _ = weak.upgrade_in_event_loop(move |ui| say(&ui, &key, &words));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compiler holds who can press; this holds what the press is: `act` sends `app.act`, the
    /// message press sends `app.press`, and each method is spelled out once.
    #[test]
    fn act_is_never_a_press_and_the_message_press_is_the_only_one() {
        assert_eq!((ACT, PRESS), ("app.act", "app.press"));
        let code = include_str!("app_act.rs").split("#[cfg(test)]").next().unwrap();
        let sends = |m: &str| code.lines().filter(|l| l.contains(&format!("\"{m}\""))).count();
        assert_eq!((sends("app.press"), sends("app.act")), (1, 1), "each method has one place");
        assert!(code.contains("send(ui, app, ACT,"), "act sends app.act");
        // The message press, and a receipt's take-back (`press_blocking`, held to one caller by `press_scan`).
        assert_eq!(code.matches("PRESS,").count(), 2, "two callers send the press");
        assert_eq!(code.matches("invoke_launch_app(").count(), 2, "send (app.act) and the take-back launcher start an app, nothing else");
    }

    #[test]
    fn a_cold_notes_is_waited_for_until_its_library_has_loaded() {
        assert_eq!(ready_key("notes"), Some("library_ready"));
        assert_eq!(ready_key("email"), None, "Email waits inside the app");
        assert!(!is_ready(&serde_json::json!({ "state": { "library_ready": false } }), "library_ready"));
        assert!(!is_ready(&serde_json::json!({ "state": {} }), "library_ready"), "no word is not ready");
        assert!(is_ready(&serde_json::json!({ "state": { "library_ready": true } }), "library_ready"));
    }

    #[test]
    fn a_note_made_while_notes_was_open_is_looked_for_again_after_a_reload() {
        let missing = Err("No note is called \"demo-mb-orion-notes.md\". The library holds: \"Shopping\"".to_string());
        assert!(library_may_be_stale("notes", "open_note", "a.md", &missing));
        assert!(!library_may_be_stale("notes", "open_note", "a.md", &Ok(serde_json::json!({ "accepted": true }))));
        assert!(!library_may_be_stale("notes", "open_note", "a.md", &Err("The library is unavailable".into())), "only a missing name");
        assert!(!library_may_be_stale("notes", "trash", "a.md", &missing), "only an open");
        assert!(!library_may_be_stale("email", "open_note", "a.md", &missing), "only Notes");
    }

    #[test]
    fn a_note_titled_like_the_file_is_not_taken_for_the_file() {
        let other = Ok(serde_json::json!({ "filename": "note-7.md", "title": "demo-mb-orion-notes.md" }));
        let same = Ok(serde_json::json!({ "filename": "demo-mb-orion-notes.md" }));
        assert!(library_may_be_stale("notes", "open_note", "demo-mb-orion-notes.md", &other), "another note opened");
        assert!(!library_may_be_stale("notes", "open_note", "demo-mb-orion-notes.md", &same), "the file opened");
        assert!(opened_another("demo-mb-orion-notes.md", &other), "still another after the reload");
        assert!(!opened_another("Orion notes", &other), "a title is not a file name, so no claim is made");
    }

    #[test]
    fn an_accepted_press_says_nothing_and_a_refused_one_says_why() {
        assert_eq!(said(&Ok(serde_json::json!({ "accepted": true, "settled": true }))), "");
        assert_eq!(said(&Ok(serde_json::json!({ "accepted": false }))), "Not opened: the app did not accept it.");
        assert_eq!(said(&Err("no message with that id.".into())), "Not opened: no message with that id.");
    }

    use std::cell::{Cell, RefCell};

    fn notes_route() -> Option<(String, Option<String>)> {
        Some(("notes".into(), Some("notes".into())))
    }

    #[test]
    fn the_real_gathering_refuses_an_app_this_desktop_does_not_open() {
        let take = crate::receipts::TakeBack::for_test("no-such-app-1625", "trash", serde_json::json!({}));
        assert_eq!(press_blocking(&take).unwrap_err(), "Nothing was pressed: this desktop does not open that app.");
    }

    fn desk_test<R>(
        up_after_polls: Option<u32>,
        wait: Duration,
        run: impl FnOnce(&Desk, &RefCell<Vec<String>>) -> R,
    ) -> R {
        let launched = RefCell::new(Vec::new());
        let polls = Cell::new(0u32);
        let is_up = |_: &str| {
            if launched.borrow().is_empty() {
                return false;
            }
            polls.set(polls.get() + 1);
            up_after_polls.is_some_and(|n| polls.get() >= n)
        };
        let launch = |name: &str| {
            launched.borrow_mut().push(name.to_string());
            true
        };
        let ready = |_: &str| true;
        let desk = Desk { is_up: &is_up, ready: &ready, launch: &launch, wait, poll: Duration::from_millis(5) };
        run(&desk, &launched)
    }

    #[test]
    fn a_closed_app_is_started_and_pressed_once_it_answers() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({ "filename": "a.md" }));
        let pressed = RefCell::new(0);
        let call = |_: &str, _: &'static str, _: &str, _: &serde_json::Value| {
            *pressed.borrow_mut() += 1;
            Ok(serde_json::json!({ "taken_back": true }))
        };
        let reply = desk_test(Some(3), Duration::from_secs(5), |desk, launched| {
            let reply = press_with(&take, notes_route(), desk, &call);
            assert_eq!(launched.borrow().as_slice(), ["notes"], "started once, the dock's way");
            reply
        });
        assert!(reply.is_ok(), "{reply:?}");
        assert_eq!(*pressed.borrow(), 1);
    }

    #[test]
    fn an_app_that_never_comes_up_is_not_pressed_and_the_words_say_so() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let call = |_: &str, _: &'static str, _: &str, _: &serde_json::Value| -> Result<serde_json::Value, String> { panic!("nothing is pressed") };
        let reply = desk_test(None, Duration::from_millis(60), |desk, _| press_with(&take, notes_route(), desk, &call));
        assert_eq!(reply.unwrap_err(), "Nothing was pressed: Notes did not open in time. Open it and press Take back again.");
    }

    #[test]
    fn an_app_that_comes_up_after_the_deadline_is_too_late() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let call = |_: &str, _: &'static str, _: &str, _: &serde_json::Value| -> Result<serde_json::Value, String> { panic!("nothing is pressed") };
        let reply = desk_test(Some(10_000), Duration::from_millis(40), |desk, launched| {
            let r = press_with(&take, notes_route(), desk, &call);
            assert_eq!(launched.borrow().len(), 1);
            r
        });
        assert!(reply.unwrap_err().contains("did not open in time"));
    }

    #[test]
    fn an_open_app_is_not_started_again_and_the_apps_own_refusal_comes_through() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let launched = RefCell::new(0);
        let (is_up, ready, launch) = (|_: &str| true, |_: &str| true, |_: &str| { *launched.borrow_mut() += 1; true });
        let desk = Desk { is_up: &is_up, ready: &ready, launch: &launch, wait: Duration::from_millis(10), poll: Duration::from_millis(5) };
        let call = |_: &str, _: &'static str, _: &str, _: &serde_json::Value| Err("not as it was made".to_string());
        assert_eq!(press_with(&take, notes_route(), &desk, &call).unwrap_err(), "not as it was made");
        assert_eq!(*launched.borrow(), 0);
    }

    /// Only the take-back route starts an app from a press: `press_message` and `act` read
    /// `is_up` and (for `act`) launch only through `send`, which `press_message` shares with
    /// today's behaviour; the take-back launcher is reached from `press_with` alone.
    #[test]
    fn only_the_take_back_route_starts_an_app_from_a_press() {
        let code = include_str!("app_act.rs").split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("launch_on_ui_thread").count(), 2, "defined once, handed to the desk once");
        assert_eq!(code.matches("(desk.launch)(").count(), 1);
        let msg = code.split("pub fn press_message").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(!msg.contains("launch") && msg.contains("send(ui, \"email\", PRESS,"), "press_message goes through send, unchanged");
    }

    fn never_pressed(_: &str, _: &'static str, _: &str, _: &serde_json::Value) -> Result<serde_json::Value, String> {
        panic!("nothing is pressed")
    }

    #[test]
    fn an_app_that_is_up_but_not_ready_is_waited_for_then_pressed_once() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let (asked, pressed) = (Cell::new(0u32), Cell::new(0u32));
        let ready = |_: &str| {
            asked.set(asked.get() + 1);
            asked.get() >= 4
        };
        let (is_up, launch) = (|_: &str| true, |_: &str| true);
        let desk = Desk { is_up: &is_up, ready: &ready, launch: &launch, wait: Duration::from_secs(5), poll: Duration::from_millis(2) };
        let call = |_: &str, _: &'static str, _: &str, _: &serde_json::Value| {
            assert!(asked.get() >= 4, "pressed before it was ready");
            pressed.set(pressed.get() + 1);
            Ok(serde_json::json!({ "taken_back": true }))
        };
        assert!(press_with(&take, notes_route(), &desk, &call).is_ok());
        assert_eq!(pressed.get(), 1);
    }

    #[test]
    fn an_app_that_is_never_ready_did_not_open_in_time_and_is_not_pressed() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let (is_up, ready, launch) = (|_: &str| true, |_: &str| false, |_: &str| true);
        let desk = Desk { is_up: &is_up, ready: &ready, launch: &launch, wait: Duration::from_millis(40), poll: Duration::from_millis(5) };
        let said = press_with(&take, notes_route(), &desk, &never_pressed).unwrap_err();
        assert_eq!(said, "Nothing was pressed: Notes did not open in time. Open it and press Take back again.");
    }

    #[test]
    fn with_no_launcher_the_answer_is_cannot_be_started_at_once() {
        let take = crate::receipts::TakeBack::for_test("notes", "trash_note", serde_json::json!({}));
        let (is_up, ready, launch) = (|_: &str| false, |_: &str| true, |_: &str| false);
        let desk = Desk { is_up: &is_up, ready: &ready, launch: &launch, wait: Duration::from_secs(60), poll: Duration::from_millis(5) };
        let began = Instant::now();
        let said = press_with(&take, notes_route(), &desk, &never_pressed).unwrap_err();
        assert_eq!(said, "Nothing was pressed: notes is closed and cannot be started.");
        assert!(began.elapsed() < Duration::from_secs(5), "no waiting for something that was never asked");
    }
}
