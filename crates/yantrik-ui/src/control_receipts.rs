//! The shell's receipts on its control surface (#1545): `take_back`, and what `describe shell`
//! publishes (`receipts_today`, `left_today`).
//!
//! `take_back` is the person's press, so it needs no card, and it is only theirs: a call that comes
//! from an agent's token, or from a program the shell cannot call the person's own, is refused with
//! nothing pressed. It takes one argument, a receipt's id, and presses nothing but the take-back that
//! receipt derives (`receipts::take_back`). The press waits on the app, so it is answered off the UI
//! thread. This is the one place `wire::app_act::press_blocking` is called from (`press_scan`): for a receipt's
//! take-back, and for the one line the direct lane added to a list (`take_back_line_now`, #1931).
//!
//! `record_made` is how a receipt for a thing a helper made through an app is written (see `receipts`):
//! the app's framework calls it, and the shell answers only the installed program of an app with a
//! take-back, naming the app by that program.
//!
//! What a helper may read of this is less than what the person sees: for a reader that is an agent,
//! no helper identity, no object label, no names, and `left_today` as counts.

use serde_json::{json, Value};
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface, Param};

use crate::left_today::Sent;
use crate::receipts::{self, Receipt, State};

/// Local midnight today, as unix seconds (the reveal reads its day from it).
pub fn day_start() -> u64 {
    today().0
}

/// Local midnight today, as unix seconds, and the day's name as the egress ledger keys it.
fn today() -> (u64, String) {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    let start = Local.from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map_or(0, |t| t.timestamp().max(0) as u64);
    (start, now.format("%Y-%m-%d").to_string())
}

/// Whether a `take_back` call may press: only the person's own, never an agent's token and never a
/// requester the shell does not call the person.
fn may_press(agent_calling: bool, requester: &crate::mind_view::Requester) -> Result<(), String> {
    if !crate::person_only::is_the_person(agent_calling, requester) {
        return Err("Only the person can take something back. Nothing was pressed.".into());
    }
    Ok(())
}

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface
        .action(
            Action::new(
                "record_made",
                "Called by an app's own framework after a helper's call made something (its answer names an object and a take-back with the app's key): \
                 the shell writes the receipt. Only the installed program of an app that has a take-back is answered; which app is never an argument. \
                 It allows nothing, runs nothing and changes no setting.",
            )
            .risk("standard")
            .arg(Param::text("action").describe("The action that made it"))
            .arg(Param::text("object_json").describe("The answer's `object`: {kind, id, label}, as JSON text"))
            .arg(Param::text("key").describe("The key the app made for the take-back"))
            .arg(Param::text("caller").optional().describe("The caller as the app saw it, as a sentence"))
            .arg(Param::integer("pid").optional().describe("The caller's process id as the app's socket saw it; the shell sorts the caller by it"))
            .arg(Param::integer("uid").optional().describe("The caller's account as the app's socket saw it"))
            .arg(Param::flag("token").optional().describe("Whether the call carried an agent token (never the token)"))
            .arg(Param::flag("mind_account").optional().describe("Whether the kernel said the caller is the mind account"))
            .arg(Param::text("cgroup").optional().describe("The caller's cgroup text, read by the app while the call was open"))
            .arg(Param::integer("started").optional().describe("The caller's process start time, read by the app while the call was open"))
            .arg(Param::text("grant").optional().describe("The grant (card id) the act spent, if it was asked"))
            .arg(Param::text("args_sha").optional().describe("SHA-256 of the act's arguments; a report joins a receipt only on this"))
            .arg(Param::text("made_by").optional().describe("Who made it, as the app recorded it")),
            made,
        )
        .action(
            Action::new(
                "record_left",
                "Called by the companion, from the shell's own process, after something it did sent a thing out of this machine (an event pushed to \
                 Google Calendar): the shell keeps a receipt and counts it in `left_today`. Any other caller is refused. It allows nothing and runs nothing.",
            )
            .risk("standard")
            .arg(Param::text("action").describe("What left, `push_to_google`"))
            .arg(Param::text("to").describe("Where it went, as the sentence names it"))
            .arg(Param::text("object_id").optional().describe("The event here, so that Take back can remove the copy"))
            .arg(Param::text("remote_id").optional().describe("The copy's id at the service")),
            left,
        )
        .action(
        Action::new(
            "take_back",
            "Take back one thing Y did, by its receipt's id (`receipts_today` in describe shell lists them). It presses the take-back that receipt \
             recorded, in the app that made it, as the person's own press: no card. Only the person may press it: an agent is refused.",
        )
        .risk("standard")
        .arg(Param::text("id").describe("The receipt's id, exactly as `receipts_today` shows it")),
        |args| {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default().trim().to_string();
            if id.is_empty() {
                return Err("take_back needs the `id` of a receipt.".into());
            }
            // A helper may not press its own, or another's, take-back: the press is the person's.
            may_press(yantrik_app_runtime::control::agent_is_calling(), &crate::mind_view::requester_now())?;
            let work = move || take_back_now(&id).map(|said| json!({ "taken_back": true, "said": said }));
            answer_later(work).map(|()| json!({ "answering": "off the UI thread" })).or_else(|work| work())
        },
    )
}

/// The one way a receipt is taken back: press its recorded take-back in the app that made it, and
/// remove a copy it sent. The `take_back` action and the Bridge desk's Take back both call this;
/// blocking, so never on the UI thread.
pub fn take_back_now(id: &str) -> Result<String, String> {
    receipts::take_back(id, &|t| crate::wire::app_act::press_blocking(t), &|remote| yantrik_companion::calendar::left::remove_from_google(remote))
}

/// The one other take-back the shell presses: the line the direct lane added to a list, taken back by Notes' own
/// `take_back_line` (#1931). The press is built by `TakeBack::for_a_line` from what Notes answered the append with,
/// and goes through the same `press_blocking`, as the shell's own press and never `app.act`. Blocking, so never on
/// the UI thread. Only the lane's Undo calls it, and the lane is the person's typing in the composer.
pub fn take_back_line_now(args: &Value) -> Result<String, String> {
    let press = receipts::TakeBack::for_a_line(args).ok_or("There is nothing exact to take back.")?;
    crate::wire::app_act::press_blocking(&press).map(|_| "Undone.".to_string())
}

/// The undo of a note the direct lane made (#1989): Notes' own `take_back_note`, built by `TakeBack::for_a_note` from what Notes
/// answered `new_note` with, and pressed as the shell's own press (`press_blocking`), never `app.act`. Notes moves that one note to
/// the Trash only while it still says what it was made as. Blocking, so never on the UI thread. Only the lane's Undo calls it.
pub fn take_back_note_now(args: &Value) -> Result<String, String> {
    let press = receipts::TakeBack::for_a_note(args).ok_or("There is nothing exact to take back.")?;
    crate::wire::app_act::press_blocking(&press).map(|_| "Undone.".to_string())
}

/// Why this call may not have the shell write a receipt, or `None`: pure, so each way in is a test. The
/// app must be the installed program of an app with a take-back (`app`); a call that carries an agent token
/// or comes from the mind account is not an app's framework.
fn refusal(app: Option<&'static str>, carries_token: bool, mind_account: bool) -> Option<&'static str> {
    if carries_token || mind_account {
        return Some("refused: only an app's own framework says what it made, and an agent or a mind is not one.");
    }
    app.is_none().then_some("refused: only the installed program of an app that can be taken back from says what it made.")
}

/// How the shell sorted the caller of an act an app reports.
#[derive(Debug, PartialEq, Eq)]
enum Sorted {
    /// The person's own press or `yos`: no receipt.
    Person,
    /// A helper, named as far as the shell could tell.
    Helper(String),
    /// Nothing about the caller was captured while it was connected (or its pid is another process's now):
    /// the thing was made by someone, so the receipt is kept, and it names no one.
    Unknown,
    /// The shell's own process, for a call the companion noted: a typed fact, not a name.
    Companion,
}

/// The facts the shell can check about processes, so each way of sorting is a test.
struct Machine<'a> {
    own_pid: u32,
    own_started: Option<u64>,
    /// When `pid` started, as `/proc` says now.
    started_now: &'a dyn Fn(u32) -> Option<u64>,
    /// The attached mind a live process belongs to by its ancestry (the harness walk).
    harness: &'a dyn Fn(u32) -> Option<String>,
    /// Whether the companion made this call (app, action, hash).
    own_call: &'a dyn Fn(&str, &str, &str) -> bool,
    /// The attached mind of `pid`, by the cgroup text captured at call time.
    by_cgroup: &'a dyn Fn(u32, Option<String>, &str, Option<u32>) -> Option<String>,
}

/// Who the app's caller was, from the facts the app captured **while the connection was open** (pid, account,
/// whether a token came, the cgroup text, the process start time), sorted with `mind_view::classify`. `/proc` is
/// read now only to see that the pid is still the same process (same start time); a caller that has exited, or
/// whose pid was reused, is sorted from what was captured. The shell's own pid is the companion only for a call
/// the companion noted (`was_own_call`); any other call from this process is the person's press.
fn sort_caller(app: &str, args: &Value, m: &Machine<'_>) -> Sorted {
    use crate::mind_view::{classify, CallerFacts, Requester};
    let number = |k: &str| args[k].as_u64().and_then(|n| u32::try_from(n).ok());
    let (pid, uid, token) = (number("pid").filter(|p| *p > 0), number("uid"), args["token"].as_bool().unwrap_or(false));
    let mind_account = args["mind_account"].as_bool().unwrap_or(false) || uid.is_some_and(yantrik_ipc_transport::mind_door::is_mind);
    let named = |r: Requester| match r {
        Requester::Person => Sorted::Person,
        Requester::Mind(name) => Sorted::Helper(name),
    };
    // A token, or the mind account: by what it is, whatever /proc says. `classify` reads a missing pid as a click.
    if token || mind_account {
        let facts = CallerFacts { pid: pid.or(Some(m.own_pid.wrapping_add(1))), agent: token.then_some(true), attached_mind: None, mind_account };
        return named(classify(&facts, m.own_pid));
    }
    let Some(pid) = pid else { return Sorted::Person };
    let started = args["started"].as_u64();
    if pid == m.own_pid {
        return match (started.is_some() && started == m.own_started, (m.own_call)(app, args["action"].as_str().unwrap_or_default(), args["args_sha"].as_str().unwrap_or_default())) {
            // The one place the OS establishes "the companion" for a call made by a process: its own, for a call it noted.
        (true, true) => Sorted::Companion,
            (true, false) => Sorted::Person,
            (false, _) => Sorted::Unknown,
        };
    }
    let Some(cgroup) = args["cgroup"].as_str() else { return Sorted::Unknown };
    // The harness walk is for a process that is still the one that called.
    let same = started.is_some() && (m.started_now)(pid) == started;
    let resolved = same.then(|| (m.harness)(pid)).flatten();
    match (m.by_cgroup)(pid, resolved, cgroup, uid) {
        Some(name) => Sorted::Helper(name),
        None => Sorted::Person,
    }
}

/// [`sort_caller`] on this machine.
fn sort_caller_here(app: &str, args: &Value) -> Sorted {
    let own = std::process::id();
    let started_now = |pid: u32| yantrik_ipc_transport::made::capture(pid).1;
    let harness = |pid: u32| crate::caller_identity::resolve(pid as i32).attached_mind;
    let own_call = |app: &str, action: &str, sha: &str| yantrik_companion::calendar::left::was_own_call(app, action, sha);
    let by_cgroup = |pid: u32, resolved: Option<String>, cgroup: &str, uid: Option<u32>| crate::mind_view_launched::attached_mind_from(pid, resolved, cgroup, uid);
    sort_caller(app, args, &Machine { own_pid: own, own_started: started_now(own), started_now: &started_now, harness: &harness, own_call: &own_call, by_cgroup: &by_cgroup })
}

/// The agent id in a maker as a record spells it (`agent <mind>:<conversation>`); empty for a program's name.
fn agent_of(maker: &str) -> String {
    match yantrik_ipc_transport::identity::Identity::parse(maker) {
        yantrik_ipc_transport::identity::Identity::Agent(id) => id,
        yantrik_ipc_transport::identity::Identity::Program(_) => String::new(),
    }
}

/// `record_made`: the receipt for a thing an app says a helper made through it. For the person's own act
/// (the app cannot tell the person's `yos` from the companion) it writes nothing and says so.
fn made(args: &Value) -> Result<Value, String> {
    let peer = yantrik_app_runtime::control::caller();
    let mind_account = peer.is_some_and(|c| c.the_mind || yantrik_ipc_transport::mind_door::is_mind(c.uid));
    // Which app is speaking is the program on the socket, never an argument: no argument names an app.
    let app = receipts::app_of(|binary| yantrik_ipc_transport::owner::is_the_installed_helper(peer.map(Into::into), binary).is_ok());
    if let Some(why) = refusal(app, yantrik_app_runtime::control::agent_is_calling(), mind_account) {
        return Err(why.into());
    }
    let field = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let object: Value = serde_json::from_str(&field("object_json")).map_err(|e| format!("`object_json` is not JSON ({e})"))?;
    let (object, _) = receipts::object_of(&json!({ "object": object })).ok_or("`object_json` names no object")?;
    let mut companion = false;
    let who = match sort_caller_here(app.unwrap_or_default(), args) {
        Sorted::Helper(name) => name,
        Sorted::Companion => {
            companion = true;
            "the companion".to_string()
        }
        Sorted::Unknown => receipts::UNIDENTIFIED.to_string(),
        Sorted::Person => return Ok(json!({ "recorded": true, "receipt": false })),
    };
    let (verified, action, sha) = (receipts::clean(&who).unwrap_or_else(|| "a helper".into()), field("action"), field("args_sha"));
    // The agent whose call it was, as the app's framework had it from this shell: the row then stands in that agent's chat.
    let agent = agent_of(&field("made_by"));
    // Named as a person knows it ("Yantrik Mind"); else as the app recorded the maker; else as the app saw the caller.
    let named = (!agent.is_empty()).then(|| crate::approvals::agent_label(&agent)).and_then(|label| receipts::clean(label.split(" (").next().unwrap_or_default()));
    let claimed = named.or_else(|| receipts::clean(&field("made_by"))).or_else(|| receipts::clean(&field("caller"))).unwrap_or_else(|| verified.clone());
    let grant = field("grant");
    let said = receipts::Said { action: &action, claimed: &claimed, verified: &verified, agent: &agent, companion, args_sha: &sha, grant: &grant };
    let made_id = object.id.clone();
    let kept = app.is_some_and(|app| receipts::made(app, object, &field("key"), &said));
    // Where it was made: the taint scope of its maker's chat, beside the thing's id, so that a correction is unasked only in that
    // chat and not after the person's + (#2031). No scope known: nothing is recorded, and a correction asks.
    if kept && app.is_some_and(|app| yantrik_ipc_transport::make_list::is_make(app, &action)) {
        if let Some(scope) = crate::control_taint_scope::scope_of_maker(&field("made_by")) {
            crate::control_taint_scope::remember_made(&made_id, &scope);
        }
    }
    if kept { Ok(json!({ "recorded": true, "receipt": true })) } else { Err("there is no take-back for that, so no receipt was written for it".into()) }
}

/// `record_left`: the companion's push to Google, as a send. Only the companion (this process, no token) may say
/// so, and only for the one thing that leaves by its hand.
fn left(args: &Value) -> Result<Value, String> {
    use crate::mind_view::{requester_now, Requester};
    let said = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let companion = Requester::Mind("the companion".into());
    if yantrik_app_runtime::control::agent_is_calling() || requester_now() != companion {
        return Err("refused: only the companion says what left by its own hand.".into());
    }
    // The app is not read from the call: the only thing that leaves by the companion's hand is a calendar event.
    if said("action") != "push_to_google" {
        return Err("refused: the companion's hand sends nothing but an event to Google Calendar.".into());
    }
    let copy = (said("object_id"), said("remote_id"));
    if receipts::left("calendar", "push_to_google", &said("to"), "the companion", true, Some((&copy.0, &copy.1))) { Ok(json!({ "recorded": true })) } else { Err("the receipt could not be written".into()) }
}

/// One receipt as `describe shell` shows it. For an agent reader: what and when, not whose or which.
fn shown(r: &Receipt, for_agent: bool) -> Value {
    let mut v = r.to_json();
    v["can_take_back"] = json!(r.state == State::Done && r.take_back.is_some());
    if for_agent {
        v["helper"] = Value::Null;
        v["card"] = Value::Null;
        v["object"] = v["object"].as_object().map(|o| json!({ "kind": o["kind"] })).unwrap_or(Value::Null);
    }
    v
}

/// `receipts_today`, oldest first.
pub fn receipts_today(for_agent: bool) -> Value {
    Value::Array(receipts::since(today().0).iter().map(|r| shown(r, for_agent)).collect())
}

/// `left_today`: the sentence, and whether the connections could be read (`connections_known`). For an
/// agent reader, the counts only.
pub fn left_today(for_agent: bool) -> Value {
    let (start, day) = today();
    let sends: Vec<Sent> = receipts::since(start)
        .iter()
        .filter(|r| r.state == State::Sent || (r.state == State::TakenBack && receipts::is_send(&r.app, &r.action)))
        .map(|r| Sent { chat: r.action == "send_chat_message", event: r.action == "push_to_google", names: r.recipients.clone(), asked: r.source == "grant" })
        .collect();
    let connections = crate::left_today::connections_today(&day);
    let count = connections.as_ref().map(|c| c.iter().map(|(_, n)| n).sum::<u64>());
    let (emails, chats, events) = (sends.iter().filter(|s| !s.chat && !s.event).count(), sends.iter().filter(|s| s.chat).count(), sends.iter().filter(|s| s.event).count());
    let web = receipts::web_since(start);
    let (searches, pages) = web.iter().map(receipts::Web::counts).fold((0, 0), |(s, p), (a, b)| (s + a, p + b));
    let counts = json!({ "emails": emails, "chat_messages": chats, "events_to_google": events, "connections": count, "connections_known": connections.is_some(), "web_searches": searches, "web_pages": pages });
    if for_agent {
        return counts;
    }
    let mut v = counts;
    v["web"] = Value::Array(web.iter().map(receipts::Web::for_the_person).collect());
    let mut summary = crate::left_today::sentence(&sends, connections.as_deref());
    if crate::voice::mic_used_since(start) {
        summary.push_str(" Voice used the microphone locally. No audio was stored or sent.");
    }
    v["sentence"] = json!(summary);
    v
}

#[cfg(test)]
mod tests {
    /// The declaration above names its action as a literal so the guard's scan can read it; it must
    /// stay the name apps' frameworks call.
    #[test]
    fn the_declared_name_is_the_one_apps_call() {
        assert_eq!(yantrik_ipc_transport::made::ACTION, "record_made");
    }

    use super::*;
    use crate::mind_view::Requester;

    #[test]
    fn take_back_is_refused_to_an_agent_and_to_a_mind() {
        assert!(may_press(true, &Requester::Person).is_err(), "an agent's token");
        assert!(may_press(false, &Requester::Mind("a mind".into())).is_err(), "a mind");
        assert!(may_press(true, &Requester::Mind("a mind".into())).is_err());
        assert!(may_press(false, &Requester::Person).is_ok());
    }

    #[test]
    fn only_the_installed_program_of_an_app_with_a_take_back_is_answered() {
        assert_eq!(refusal(Some("calendar"), false, false), None);
        assert!(refusal(None, false, false).is_some(), "a program that is not the installed app");
        assert!(refusal(Some("calendar"), true, false).is_some(), "an agent token");
        assert!(refusal(Some("calendar"), false, true).is_some(), "the mind account");
    }

    /// A machine of the test's own: this process is 100 (started at tick 5000); 4242 is Hermes's (cgroup `hermes`),
    /// anything else with a captured cgroup is the person's; what is running now is whatever `now` says.
    fn sorted(args: Value, now: impl Fn(u32) -> Option<u64>, own_call: bool) -> Sorted {
        let by_cgroup = |_: u32, resolved: Option<String>, cgroup: &str, _: Option<u32>| resolved.or_else(|| cgroup.contains("hermes").then(|| "Hermes".to_string()));
        sort_caller("calendar", &args, &Machine { own_pid: 100, own_started: Some(5000), started_now: &now, harness: &|_| None, own_call: &|_, _, _| own_call, by_cgroup: &by_cgroup })
    }

    #[test]
    fn the_caller_is_sorted_from_what_was_captured_while_it_was_connected() {
        let gone = |_: u32| None;
        // A mind with no token that has exited by now: named from the cgroup the app read during the call.
        let hermes = json!({ "pid": 4242, "uid": 1000, "started": 70, "cgroup": "0::/user.slice/hermes.scope\n" });
        assert_eq!(sorted(hermes, gone, false), Sorted::Helper("Hermes".into()));
        // The person's own `yos` that has exited: a captured cgroup that names no mind is the person, whatever /proc says now.
        let person = json!({ "pid": 4300, "uid": 1000, "started": 71, "cgroup": "0::/user.slice/session-2.scope\n" });
        assert_eq!(sorted(person.clone(), gone, false), Sorted::Person);
        // Its pid reused by a mind's process since: still the person (the live start time differs, nothing is read from it).
        assert_eq!(sorted(person, |_| Some(99_999), false), Sorted::Person);
        // Nothing captured (the caller was gone before the app could read it): a receipt, naming no one.
        assert_eq!(sorted(json!({ "pid": 4300, "uid": 1000 }), gone, false), Sorted::Unknown);
        // A token, the mind account, a click.
        assert_eq!(sorted(json!({ "pid": 4300, "token": true }), gone, false), Sorted::Helper("an agent".into()));
        assert_eq!(sorted(json!({ "token": true }), gone, false), Sorted::Helper("an agent".into()));
        assert_eq!(sorted(json!({ "pid": 4300, "mind_account": true }), gone, false), Sorted::Helper("a mind".into()));
        assert_eq!(sorted(json!({}), gone, false), Sorted::Person);
    }

    #[test]
    fn a_captured_cgroup_is_sorted_by_the_real_rules_for_the_person_and_for_a_mind() {
        use crate::mind_view_launched::attached_mind_with;
        // The shell's own login-session scope, the person's terminal in it, and a Mind View scope under the manager.
        const OWN: &str = "0::/user.slice/user-1000.slice/session-2.scope\n";
        const MIND_VIEW: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/yantrik-mindview-70-1-0.scope\n";
        let sorted = |captured: &str| attached_mind_with(4300, |_| None, |_| Some(captured.to_string()), Some(OWN), Some(1000), Some(1000));
        assert_eq!(sorted(OWN), None, "a caller in the shell's own session that has since exited is the person");
        assert!(sorted(MIND_VIEW).is_some(), "an app launched in Mind View is a mind, named or not");
        assert!(sorted("0::/system.slice/other.service\n").is_some(), "anything else fails closed");
    }

    /// The chat finds what a mind made by the agent on the receipt. Written empty, no row ever stood there.
    #[test]
    fn a_made_thing_is_filed_under_the_agent_that_made_it() {
        assert_eq!(super::agent_of("agent mind:main"), "mind:main");
        for program in ["yantrik_mind.py", "agent", "", "an agent through python3"] {
            assert_eq!(super::agent_of(program), "", "{program:?}");
        }
        let src = include_str!("control_receipts.rs");
        let made = src.split_once("fn made(args: &Value)").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(made.contains("agent_of(&field(\"made_by\"))") && made.contains("agent: &agent"));
    }

    #[test]
    fn the_shells_own_process_is_the_companion_only_for_a_call_the_companion_made() {
        let own = json!({ "pid": 100, "uid": 1000, "started": 5000, "action": "add_event", "args_sha": "ab" });
        assert_eq!(sorted(own.clone(), |_| None, true), Sorted::Companion);
        assert_eq!(sorted(own, |_| None, false), Sorted::Person, "a notification button's press from this process");
        // The same pid but not the same process (the shell restarted since): not the companion, not the person.
        let old = json!({ "pid": 100, "uid": 1000, "started": 4000, "action": "add_event", "args_sha": "ab" });
        assert_eq!(sorted(old, |_| None, true), Sorted::Unknown);
    }

    #[test]
    fn only_the_companion_says_what_left_by_its_hand() {
        let src = include_str!("control_receipts.rs").split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("requester_now() != companion") && src.contains("said(\"action\") != \"push_to_google\""));
    }

    #[test]
    fn the_action_is_the_one_the_apps_framework_calls() {
        assert_eq!(yantrik_ipc_transport::made::ACTION, "record_made", "declared as a literal here, for the surface scans");
    }

    #[test]
    fn the_app_is_the_program_and_never_an_argument() {
        assert_eq!(receipts::app_of(|binary| binary == "yantrik-calendar"), Some("calendar"));
        assert_eq!(receipts::app_of(|binary| binary == "yantrik-notes"), Some("notes"), "Notes has its take-back row now (#1554)");
        assert_eq!(receipts::app_of(|binary| binary == "yantrik-weather"), None, "an app with no row");
        assert_eq!(receipts::app_of(|_| false), None);
        // `made` never reads `app` from the call: its arguments are the action, the object, the key, the caller.
        let src = include_str!("control_receipts.rs").split("#[cfg(test)]").next().unwrap();
        // No handler in this file reads `app` from its arguments, under any name for the reader.
        assert!(!src.contains("(\"app\")") && !src.contains("[\"app\"]"), "an argument named app is read, or declared, here");
    }
}
