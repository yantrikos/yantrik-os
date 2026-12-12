//! The question "may this mail go out?", asked in the shell's own words (#1026, 520 gate).
//!
//! The companion's mail tools send through `email-service` and nothing in that path asked the
//! person: a tool graded `standard` runs under the companion's own ceiling, and the policy
//! engine's "ask" only writes a log line. On VM 520 three replies left the person's mailbox with
//! no card in `auto` and in `ask`. The Email app publishes no `send` on purpose (a draft can be
//! read, mail that has gone cannot be taken back), so there was no action for a card to be about.
//!
//! This is that action, and the whole of it: `send_mail` is **sensitive** and its description says
//! it cannot be undone, which is what makes every mode but full bypass raise a card
//! (`gate::decide`, the same reading as `calendar.delete_event`), and plan mode refuse. Full
//! bypass asks as well: it is in `always_asked` (#164), because mail cannot be recalled. `send_mail`
//! itself sends nothing: the handler refuses, always. The companion asks with `request_approval`,
//! waits for the person, and hands the id of the Allow to the email service, which spends it.
//!
//! A Mind has no such route (the email service is not on its door), so the shell takes it (#1666):
//! `send_mail_asked` takes the mail, raises the card for exactly that mail through the same
//! `request_approval`, waits off the UI thread, and after the person's Allow hands the mail to the
//! email service as the shell, the person's own process, with the grant unspent and the agent's token
//! beside it. The service spends it once, bound to these bytes and to that agent. The Mind never holds
//! an approval id; it gets `sent` or one sentence. One approvals module, one card, one place a person
//! says yes.
//!
//! The card shows the whole mail: every recipient, the whole subject and the whole body, each
//! quoted so text inside one cannot pose as another field. A mail the card cannot show whole is
//! refused (`approval_bounds`: "shown whole or not asked about"), never clipped: what the person
//! cannot read, they cannot allow. The grant is bound to exactly these values.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};
use yantrik_ipc_contracts::email::{method, SendAskedRequest};

use crate::approvals::{self, Status};
use crate::App;

/// The action's name, as the companion asks about it.
pub const ACTION: &str = "send_mail";

/// The grade it is published at: above `standard`, so a `tool_permission: standard` ceiling refuses it.
pub const GRADE: &str = "sensitive";

/// What a person reads on the card. "Cannot be undone" is the phrase `gate::unrecoverable` reads.
pub const PURPOSE: &str = "Send an email from one of the person's accounts, to people outside this machine. \
                           Once sent it cannot be undone. A Mind sends with `send_mail_asked`, which asks the person with \
                           a card that shows the whole mail, and sends it when they allow it; this question is the \
                           card it is made from and sends nothing by itself.";

/// The action a Mind calls to send a mail (#1666): the shell asks the person itself and sends after
/// their Allow. The Mind reaches it as `shell.send_mail` through its bridge, which hands the mail
/// here and nothing else.
pub const ASKED_ACTION: &str = "send_mail_asked";

/// Graded `safe`, as `request_approval` is, and for the same reason: asking is not deciding. The
/// dispatch lets it run in every mode, and the action itself raises the card for [`ACTION`] from the
/// mail it was given: sensitive, cannot be undone, asked in every mode but full bypass and refused in
/// plan, by the same decision table every card comes from. No sentence of its own says "cannot be
/// undone", or the dispatch would ask a second, empty question before the real one.
pub const ASKED_GRADE: &str = "safe";

pub const ASKED_PURPOSE: &str = "Send an email from one of the person's accounts. This asks the person with a card that \
    shows the whole mail, and sends it when they allow it. You get back `sent`, or one sentence saying why \
    nothing went: they said no, nobody answered, or the mail could not be asked about. Use it whenever the person \
    asked you to send a mail; open a draft in the Email app only when they asked for a draft, or said no to the card.";

/// How long the person is waited for: the card's own life, and a little for the answer to be read.
const WAIT: Duration = Duration::from_secs(approvals::REQUEST_TTL.as_secs() + 5);

/// The only program a mail, a grant and a token are handed to: the installed email service, read from
/// the kernel before anything is written (#1638's rule, the same as the person's own path).
const EMAIL_SERVICE: &str = "email-service";

/// How long the email service gets to hand the mail to the mail server.
const SERVICE_WAIT: Duration = Duration::from_secs(90);

/// The most the whole of a send may take: the card's life plus the service's. `yos` and the bridge
/// wait longer than this (`WAITING_ACTIONS`, `MAIL_ASKED_TIMEOUT`), so a mail never goes out after the
/// Mind was told it failed. A test and a selftest pin the ordering.
pub const LONGEST_SEND: Duration = Duration::from_secs(WAIT.as_secs() + SERVICE_WAIT.as_secs());

/// Why an agent is being left alone, and for how long.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Quiet {
    /// The person said no: [`approvals::DENIAL_QUIET`].
    Declined,
    /// The card expired with no answer: [`UNANSWERED_QUIET`].
    Unanswered,
}

/// After a card nobody answered, the same agent puts up no new mail card for this long: the person is away or
/// busy, and asking again is how a stack of cards and critical notifications builds up.
pub const UNANSWERED_QUIET: Duration = Duration::from_secs(300);

impl Quiet {
    fn lasts(self) -> Duration {
        match self {
            Quiet::Declined => approvals::DENIAL_QUIET,
            Quiet::Unanswered => UNANSWERED_QUIET,
        }
    }
}

/// When each agent was last told no, or got no answer. After either, nothing from that agent is put up
/// for the time that kind lasts, whatever the mail says: the store's own quiet is for the identical
/// request, and one changed character would otherwise be a new card, a new screen grab and a new
/// critical notification (#1672 review).
static LEFT_ALONE: Mutex<Option<HashMap<String, (Instant, Quiet)>>> = Mutex::new(None);

fn left_alone(agent: &str, at: Instant, why: Quiet) {
    LEFT_ALONE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(agent.to_string(), (at, why));
}

/// How long `agent` is still left alone at `now`, and why.
fn quiet_left(agent: &str, now: Instant) -> Option<(u64, Quiet)> {
    let held = LEFT_ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, why) = *held.as_ref()?.get(agent)?;
    let over = now.checked_duration_since(at)?;
    why.lasts().checked_sub(over).map(|left| (left.as_secs() + 1, why))
}

/// The sentence for an agent that is being left alone.
fn quiet_sentence(left: u64, why: Quiet) -> String {
    match why {
        Quiet::Declined => format!(
            "the person said no to a mail from you a moment ago, so no mail from you is put in front of them for {left} more seconds, \
             whatever it says. Do not ask again unless they bring it up. Nothing was sent."
        ),
        Quiet::Unanswered => format!(
            "the last card for a mail from you was not answered, so no mail from you is put in front of the person for {left} more seconds, \
             whatever it says. They are away or busy; do not ask again until they are back. Nothing was sent."
        ),
    }
}

/// Whether the email service answers on its socket, asked before any card: a card for a mail that
/// cannot go is a press that leads nowhere.
fn service_is_up() -> bool {
    #[cfg(unix)]
    {
        let address = yantrik_ipc_transport::RpcServer::default_address("email");
        std::os::unix::net::UnixStream::connect(address).is_ok()
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// The agents with a mail waiting on the person: one card at a time each, so a Mind cannot stack
/// cards or put a declined mail up again while an earlier one is still on screen.
static WAITING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

struct Waiting(String);

impl Waiting {
    fn enter(agent: &str) -> Result<Waiting, String> {
        let mut held = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        if !held.get_or_insert_with(HashSet::new).insert(agent.to_string()) {
            return Err("a mail from this agent is already waiting for the person's answer, and only one card is put up at a time. \
                        Wait for that answer; do not ask again. Nothing was sent."
                .to_string());
        }
        Ok(Waiting(agent.to_string()))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(held) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            held.remove(&self.0);
        }
    }
}

fn list(args: &serde_json::Value, key: &str) -> Vec<String> {
    match args.get(key) {
        Some(serde_json::Value::String(s)) => s.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(),
        Some(serde_json::Value::Array(all)) => all.iter().filter_map(|a| a.as_str()).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(),
        _ => Vec::new(),
    }
}

fn plain(args: &serde_json::Value, key: &str) -> String {
    args.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string()
}

/// The mail as given, checked as the email service checks it: refused here, before any card, with a
/// sentence, rather than put to the person and refused after their Allow. Nothing is cleaned.
pub(crate) fn mail_of(args: &serde_json::Value) -> Result<SendAskedRequest, String> {
    let request = SendAskedRequest {
        account: plain(args, "account"),
        to: list(args, "to"),
        cc: list(args, "cc"),
        bcc: list(args, "bcc"),
        subject: plain(args, "subject"),
        body: plain(args, "body"),
        in_reply_to: Some(plain(args, "in_reply_to")).filter(|t| !t.is_empty()),
        approval_id: None,
    };
    for (name, value) in [("account", &request.account), ("subject", &request.subject)] {
        if value.trim().is_empty() {
            return Err(format!("`{name}` is needed, as text: nothing was sent."));
        }
    }
    if request.to.is_empty() {
        return Err("a mail needs at least one recipient in `to`: nothing was sent.".to_string());
    }
    request.refuse_unsafe_values()?;
    Ok(request)
}

/// The sentence for an Allow that did not lead to a mail on its way, or `None` for one that did.
fn outcome(status: Option<Status>) -> Option<&'static str> {
    match status {
        Some(Status::Granted) => None,
        Some(Status::Denied) => Some("the person said no to this mail. Nothing was sent. That is an answer, not an error: do not ask again unless they bring it up."),
        Some(Status::Consumed) => Some("the Allow for this mail had already been spent, so nothing was sent."),
        Some(Status::Pending) | Some(Status::Expired) | None => Some("nobody answered the card for this mail in time, so nothing was sent."),
    }
}

/// The email service's codes for what happened to a mail it was handed, as `send_asked.rs` sets them.
const NO_GRANT: i32 = -32010;
const PROVIDER_FAILED: i32 = -32013;
/// A failure to talk to the service at all (no answer, a peer that is not the installed service, a timeout).
const TRANSPORT: i32 = -32000;

/// What came of the hand-off to the email service, in a sentence. `allowed` is whether a pressed Allow
/// stands behind it (false in full bypass, where nothing is asked).
/// - `PROVIDER_FAILED`: the service spent the grant and the mail server did not take the mail. The Allow is used up.
/// - `NO_GRANT` with no Allow: the mode changed between the shell's check and the service's, so the
///   service wanted an Allow nobody was asked for. Said plainly, not in the service's own words.
/// - a transport failure: not known whether it went.
/// - anything else: the service's own sentence, which says nothing was sent.
fn refusal_after_allow(code: i32, said: &str, allowed: bool) -> String {
    let said = said.trim();
    match code {
        TRANSPORT => "the email service did not answer as expected, so it is not known whether the mail went. Do not send it again \
                      unless the person says it did not arrive."
            .to_string(),
        NO_GRANT if !allowed => "The person changed the mode while this mail waited; nothing was sent. Ask again.".to_string(),
        PROVIDER_FAILED if allowed => format!(
            "the mail server did not take the mail ({}). The person's Allow is used up, so a new card and a new Allow are needed to try again.",
            said.trim_end_matches('.')
        ),
        PROVIDER_FAILED => format!("the mail server did not take the mail ({}). Nothing was asked this time, and it was not sent.", said.trim_end_matches('.')),
        _ => said.to_string(),
    }
}

/// `send_mail_asked`: ask the person for exactly this mail, and send it when they allow it.
///
/// Runs in the dispatch of an agent's call. It validates the mail, raises the card through the same
/// `request_approval` every card comes from (so the mode, the ceiling, the reach and the limits
/// apply, and the card is drawn in the agent's pane), then waits OFF the UI thread, and after the
/// Allow hands the mail to the email service as the shell — the person's own process — with the
/// grant unspent: the service spends it, bound to these bytes and to this agent. The caller never
/// holds an approval id, and learns `sent` or one sentence.
fn send_asked(args: &serde_json::Value, ui: &slint::Weak<App>) -> Result<serde_json::Value, String> {
    let agent = match crate::control_agent_terminal::calling_agent() {
        Some(Ok(agent)) => agent.to_string(),
        Some(Err(why)) => return Err(format!("{why} Nothing was sent.")),
        None => {
            return Err("this action is for a Mind or another agent. The person's own mail goes with `yos send-mail < mail.json`. \
                        Nothing was asked and nothing was sent."
                .to_string())
        }
    };
    let mail = mail_of(args).map_err(|why| if why.to_lowercase().contains("nothing was sent") { why } else { format!("{why} Nothing was sent.") })?;
    if let Some((left, why)) = quiet_left(&agent, Instant::now()) {
        return Err(quiet_sentence(left, why));
    }
    if !service_is_up() {
        return Err("the email service is not running, so no card was put up. Nothing was sent.".to_string());
    }
    let waiting = Waiting::enter(&agent)?;
    let card = mail.card_args();
    let reply = crate::control_approvals::request_approval(
        &serde_json::json!({
            "app": "shell", "action": ACTION, "grade": GRADE, "args_json": card,
            "purpose": PURPOSE, "requester": agent,
        }),
        ui,
    )
    .map_err(|why| format!("{} Nothing was sent.", why.trim_end()))?;
    // Where the Allow is: an id to wait on, or none where the mode asks nobody (full bypass), in
    // which case the service reads the mode itself and records the mail before it goes.
    let id = match reply["status"].as_str() {
        // Only full bypass asks nobody, and the service then records the mail and sends. Any other
        // mode answering "not needed" is not an Allow, and nothing goes on it.
        Some("not_needed") if crate::mind_mode::current() == crate::mind_mode::Mode::Bypass => None,
        Some("not_needed") => return Err("the shell answered that nobody needs to be asked, which only full bypass does, so nothing was asked and nothing was sent.".to_string()),
        _ => Some(reply["request_id"].as_str().map(str::to_string).ok_or("the shell did not say which request this is, so nothing was asked and nothing was sent.")?),
    };
    let agent_name = agent.clone();
    let token = yantrik_app_runtime::control::agent_token();
    let pid = yantrik_app_runtime::control::caller().map(|c| c.pid).filter(|p| *p > 0);
    let work = move || {
        let _waiting = waiting;
        if let Some(id) = &id {
            let until = Instant::now() + WAIT;
            while approvals::status(id) == Some(Status::Pending) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(250));
            }
            let status = approvals::status(id);
            match status {
                Some(Status::Denied) => left_alone(&agent_name, Instant::now(), Quiet::Declined),
                Some(Status::Pending) | Some(Status::Expired) | None => left_alone(&agent_name, Instant::now(), Quiet::Unanswered),
                _ => {}
            }
            if let Some(why) = outcome(status) {
                return Err(why.to_string());
            }
        }
        let has_allow = id.is_some();
        let mut params = serde_json::to_value(SendAskedRequest { approval_id: id, ..mail }).map_err(|_| "the mail could not be put together; nothing was sent.".to_string())?;
        if let Some(token) = token {
            params[yantrik_ipc_transport::gate::AGENT_TOKEN] = serde_json::json!(token);
        }
        if let Some(pid) = pid {
            params["agent_pid"] = serde_json::json!(pid);
        }
        match yantrik_ipc_transport::SyncRpcClient::for_service("email")
            .with_timeout(SERVICE_WAIT)
            .expecting_installed_helper(EMAIL_SERVICE)
            .call(method::SEND_ASKED, params) {
            Ok(_) => Ok(serde_json::json!("sent")),
            Err(e) => Err(refusal_after_allow(e.code, &e.message, has_allow)),
        }
    };
    yantrik_app_runtime::control::answer_later(work)
        .map(|()| serde_json::json!({ "answering": "off the UI thread" }))
        .or_else(|work| work())
}

pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    let ui = ui.as_weak();
    surface
    .action(
        Action::new(ASKED_ACTION, ASKED_PURPOSE)
            .risk(ASKED_GRADE)
            .arg(Param::text("account").describe("The address it is sent from, one of the person's"))
            .arg(Param::text("to").describe("Recipients, bare addresses, comma separated"))
            .arg(Param::text("cc").describe("Copied recipients, comma separated").optional())
            .arg(Param::text("bcc").describe("Blind-copied recipients, comma separated").optional())
            .arg(Param::text("subject").describe("The whole subject"))
            .arg(Param::text("body").describe("The whole body"))
            .arg(Param::text("in_reply_to").describe("The Message-ID this answers, to thread it").optional()),
        move |args| send_asked(args, &ui),
    )
    .action(
        Action::new(ACTION, PURPOSE)
            .risk(GRADE)
            .arg(Param::text("account").describe("The address it is sent from").optional())
            .arg(Param::text("to").describe("Recipients, in full").optional())
            .arg(Param::text("cc").describe("Copied recipients, in full").optional())
            .arg(Param::text("bcc").describe("Blind-copied recipients, in full").optional())
            .arg(Param::text("subject").describe("The whole subject, quoted").optional())
            .arg(Param::text("body").describe("The whole body, quoted").optional())
            .arg(Param::text("in_reply_to").describe("The Message-ID of the mail this answers, quoted: the thread it is filed into").optional()),
        |_| {
            Err("send_mail is the question the card is made from and sends nothing by itself. To send a mail, \
                 call send_mail_asked: it asks the person with a card that shows the whole mail, and sends \
                 it when they allow it. Nothing was sent."
                .to_string())
        },
    )
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use yantrik_ipc_transport::gate::{self, Authority, Mode as GateMode};

    use super::*;
    use crate::mind_mode::{Decision, Mode, Modes};

    /// The grade and sentence the surface publishes: read from the declaration itself, so a
    /// regrade in `actions` (not only in this test's copy of it) is what the tests decide on.
    fn published() -> (String, String) {
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        let declaration = production.split("Action::new(").find(|d| d.starts_with("ACTION, PURPOSE)")).or_else(|| production.split("Action::new(").nth(1)).expect("the declaration");
        assert!(declaration.starts_with("ACTION, PURPOSE)"), "the action is not declared with ACTION and PURPOSE");
        assert!(declaration.contains(".risk(GRADE)"), "the action is not published at GRADE");
        (GRADE.to_string(), PURPOSE.to_string())
    }

    fn authority(mode: &str) -> Authority {
        Authority { ceiling: "dangerous".into(), mode: GateMode::named(mode), granted: false, asks_above: None }
    }

    #[test]
    fn it_is_published_as_sensitive_and_as_what_cannot_be_undone() {
        let (grade, said) = published();
        assert_eq!(grade, "sensitive", "the grade under the machine ceiling");
        assert!(gate::unrecoverable(&said), "{said}");
        assert!(crate::approvals::shown_whole(&grade, &said), "the card shows it whole or not at all");
    }

    /// 520 gate, 30 Oct: mail went out in `auto` and in `ask` with no card. The shell's real
    /// decision table, on the values the surface really publishes.
    #[test]
    fn the_shell_asks_in_every_mode_but_full_bypass_and_refuses_in_plan() {
        let (grade, said) = published();
        let cannot_be_undone = gate::unrecoverable(&said);
        let decide = |mode| crate::mind_mode_set::modes_in(mode).decide("", &grade, "shell", ACTION, cannot_be_undone, "dangerous", Instant::now());
        for mode in [Mode::Ask, Mode::Auto] {
            assert!(matches!(decide(mode), Decision::Ask), "{mode:?} did not ask");
        }
        assert!(matches!(decide(Mode::Plan), Decision::Refuse { .. }), "plan");
        assert!(matches!(decide(Mode::Bypass), Decision::Run { .. }), "full bypass asks nothing (decision D)");
        // The wire gate answers for it below: `send_mail` is `always_asked`, which every mode but full bypass asks.
        // The wire gate agrees, on the same values.
        for mode in ["ask", "auto", "bypass", "plan"] {
            assert!(gate::decide(&authority(mode), "shell", ACTION, &grade, &said).is_err(), "{mode}");
        }
        assert!(gate::decide(&authority("bypass_all"), "shell", ACTION, &grade, &said).is_ok(), "full bypass asks nothing, and the line is written");
        let granted = Authority { granted: true, ..authority("auto") };
        assert!(gate::decide(&granted, "shell", ACTION, &grade, &said).is_ok());
    }

    /// What the card will do with a mail: a short one is put up; one it cannot show whole is not.
    #[test]
    fn a_short_mail_fits_the_card_and_a_long_one_is_refused_rather_than_clipped() {
        let (grade, said) = published();
        let whole = crate::approvals::shown_whole(&grade, &said);
        let quoted = |t: &str| serde_json::Value::String(serde_json::Value::String(t.to_string()).to_string());
        let mail = |body: &str| {
            serde_json::json!({
                "account": "ada@example.com", "to": quoted("priya@example.com"),
                "subject": quoted("Plans; to: someone@else.example"), "body": quoted(body),
            })
        };
        assert_eq!(crate::approval_bounds::refusal(&mail("Thanks, Monday works."), None, whole), None);
        let long = "x".repeat(400);
        assert!(crate::approval_bounds::refusal(&mail(&long), None, whole).is_some(), "a body the card cannot show whole");
    }

    // ── send_mail_asked (#1666) ─────────────────────────────────────────────────────────

    fn given() -> serde_json::Value {
        serde_json::json!({
            "account": "ada@example.com", "to": "priya@example.com, dan@example.com", "cc": "eve@example.com",
            "subject": "Plans", "body": "Monday works.", "in_reply_to": "<t@example.com>",
        })
    }

    /// The dispatch lets the action run in every mode but plan, and says nothing the gate reads as
    /// "cannot be undone": the card is the action's own, raised from the mail it was given.
    #[test]
    fn the_asked_action_is_published_so_that_it_runs_and_asks_for_itself() {
        assert!(!gate::unrecoverable(ASKED_PURPOSE) && !gate::open_ended(ASKED_PURPOSE), "{ASKED_PURPOSE}");
        assert!(!yantrik_ipc_transport::always_asked::always_asked("shell", ASKED_ACTION), "the dispatch must not ask about the asker");
        for mode in ["ask", "auto", "bypass", "bypass_all"] {
            assert!(gate::decide(&authority(mode), "shell", ASKED_ACTION, ASKED_GRADE, ASKED_PURPOSE).is_ok(), "{mode}");
        }
        // Plan mode: the action runs and the card machinery refuses the question it raises.
        let refused = crate::mind_mode_set::modes_in(Mode::Plan).decide("", GRADE, "shell", ACTION, true, "dangerous", Instant::now());
        assert!(matches!(refused, Decision::Refuse { .. }), "plan raises no card and sends nothing");
        // And the card it raises is the one `send_mail` is: sensitive, cannot be undone, asked in every mode but Bypass, which asks nothing (#1687).
        for mode in [Mode::Ask, Mode::Auto, Mode::Bypass] {
            let decide = |m| crate::mind_mode_set::modes_in(m).decide("", GRADE, "shell", ACTION, true, "dangerous", Instant::now());
            assert!(matches!(decide(mode), Decision::Ask), "{mode:?}");
        }
    }

    /// No sentence anywhere tells a Mind it cannot send, and the words name the way to.
    #[test]
    fn nothing_tells_a_mind_it_cannot_send() {
        for said in [ASKED_PURPOSE, PURPOSE] {
            let lower = said.to_lowercase();
            for banned in ["cannot send", "can't send", "does not send", "not a way to send", "sends nothing itself", "press send yourself"] {
                assert!(!lower.contains(banned), "`{banned}` in: {said}");
            }
        }
        assert!(ASKED_PURPOSE.contains("asks the person with a card that shows the whole mail, and sends it when they allow it"));
        assert!(PURPOSE.contains("send_mail_asked"));
    }

    /// The mail the card shows is the mail the service is given, byte for byte: both are made from
    /// the one `SendAskedRequest`, and the grant is bound to its `card_args`.
    #[test]
    fn the_card_and_the_mail_sent_are_one_value() {
        let mail = mail_of(&given()).expect("a good mail");
        assert_eq!(mail.to, ["priya@example.com", "dan@example.com"]);
        assert_eq!(mail.cc, ["eve@example.com"]);
        assert_eq!(mail.in_reply_to.as_deref(), Some("<t@example.com>"));
        assert!(mail.approval_id.is_none(), "no approval id is ever taken from the caller");
        let card = mail.card_args();
        assert_eq!(card, yantrik_ipc_contracts::email::send_mail_card_args(
            "ada@example.com", &mail.to, &mail.cc, &mail.bcc, "Plans", "Monday works.", Some("<t@example.com>")));
        // An id the caller slips in among the arguments is not read.
        let mut sneaky = given();
        sneaky["approval_id"] = serde_json::json!("appr-1");
        assert!(mail_of(&sneaky).unwrap().approval_id.is_none());
    }

    #[test]
    fn a_mail_that_cannot_be_sent_is_refused_before_any_card_with_a_sentence() {
        let bad = |key: &str, value: serde_json::Value| {
            let mut mail = given();
            mail[key] = value;
            mail_of(&mail).expect_err(key)
        };
        assert!(bad("to", serde_json::json!("")).contains("recipient"));
        assert!(bad("subject", serde_json::json!("a\nBcc: x@evil.example")).to_lowercase().contains("nothing was sent"));
        assert!(bad("account", serde_json::json!("")).contains("`account`"));
        assert!(bad("to", serde_json::json!("Priya <priya@example.com>")).to_lowercase().contains("nothing was sent"));
        assert!(bad("bcc", serde_json::json!("a b@example.com")).to_lowercase().contains("nothing was sent"));
    }

    /// One card at a time per agent, and another agent is not held up by it.
    #[test]
    fn one_card_at_a_time_per_agent() {
        let first = Waiting::enter("hermes:test-1666-a").expect("the first");
        let again = Waiting::enter("hermes:test-1666-a").err().expect("a second card for the same agent");
        assert!(again.contains("already waiting") && again.contains("Nothing was sent"), "{again}");
        let other = Waiting::enter("hermes:test-1666-b").expect("another agent is not held up");
        drop(first);
        Waiting::enter("hermes:test-1666-a").expect("free again once it is answered");
        drop(other);
    }

    /// Every way the person's answer can come out, in one sentence, and only an Allow goes on.
    #[test]
    fn only_a_pressed_allow_goes_on() {
        assert!(outcome(Some(Status::Granted)).is_none());
        for status in [Some(Status::Denied), Some(Status::Expired), Some(Status::Pending), Some(Status::Consumed), None] {
            let said = outcome(status).expect("no send");
            assert!(said.to_lowercase().contains("nothing was sent"), "{status:?}: {said}");
        }
        assert!(outcome(Some(Status::Denied)).unwrap().contains("do not ask again"));
    }

    /// Every way the hand-off can come out, in one sentence each, and only a provider failure after an Allow says it is used up.
    #[test]
    fn a_provider_failure_after_the_allow_says_the_allow_is_used_up() {
        let refused = "That approval is bound to a different mail than this one. Nothing was sent.";
        assert_eq!(refusal_after_allow(-32011, refused, true), refused);
        let unknown = refusal_after_allow(TRANSPORT, "Service at x is unreachable", true);
        assert!(unknown.contains("not known whether") && !unknown.contains("used up") && !unknown.contains("Service at"), "{unknown}");
        let failed = refusal_after_allow(PROVIDER_FAILED, "SMTP error: 550 mailbox unavailable", true);
        assert!(failed.contains("Allow is used up") && failed.contains("new card and a new Allow"), "{failed}");
        assert!(!failed.to_lowercase().contains("nothing was sent"), "it is not known that nothing went: {failed}");
        let unasked = refusal_after_allow(PROVIDER_FAILED, "SMTP error: 550", false);
        assert!(!unasked.contains("used up") && unasked.contains("not sent"), "no Allow stood behind it: {unasked}");
    }

    /// The mode changing between the shell's check and the service's: a plain sentence, not the service's DOOR text.
    #[test]
    fn a_mode_that_changed_while_the_mail_waited_is_said_plainly() {
        let door = "GRANT: an agent's mail goes only with the person's Allow. Ask for `shell.send_mail` (request_approval…) hand the request id over here as `approval_id`";
        let said = refusal_after_allow(NO_GRANT, door, false);
        assert_eq!(said, "The person changed the mode while this mail waited; nothing was sent. Ask again.");
        assert!(!said.contains("approval_id") && !said.contains("GRANT"));
        // With an Allow, a refusal for want of a grant is the service's own (a ceiling, say).
        assert_eq!(refusal_after_allow(NO_GRANT, "CEILING: no.", true), "CEILING: no.");
    }

    /// Nothing about the person's mail comes back: the refusals name no account, folder or address
    /// of theirs, and the answer for a send is the one word.
    #[test]
    fn the_caller_learns_nothing_about_the_mailboxes() {
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        for forbidden in ["method::ACCOUNTS", "LIST_FOLDERS", "LIST_MESSAGES", "GET_MESSAGE", "SEARCH"] {
            assert!(!production.contains(forbidden), "{forbidden}: the shell reads no mail on a Mind's behalf");
        }
        assert!(production.contains("Ok(_) => Ok(serde_json::json!(\"sent\"))"), "the answer is `sent`");
    }

    /// The shell asks before it sends and spends nothing itself: the grant goes to the service
    /// unspent, bound to the agent, and the card comes from the one `request_approval`.
    #[test]
    fn the_shell_asks_first_and_hands_the_grant_on_unspent() {
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        let body = production.split("fn send_asked(").nth(1).expect("send_asked");
        let asked = body.find("request_approval(").expect("it asks");
        let sent = body.find("method::SEND_ASKED").expect("it sends");
        assert!(asked < sent, "the card comes before the send");
        assert!(!body.contains("consume") && !body.contains("approvals::consume"), "the shell spends nothing: the service does, bound to these bytes");
        assert!(body.contains("agent_token()") && body.contains("agent_pid"), "the grant is spent for the agent that asked");
    }

    /// #1672 B and round 3: a no silences the agent, and so does a card nobody answered, whatever the next mail says.
    #[test]
    fn a_no_silences_the_agent_whatever_the_next_mail_says() {
        let agent = "hermes:test-1672-b";
        let now = Instant::now();
        assert!(quiet_left(agent, now).is_none());
        left_alone(agent, now, Quiet::Declined);
        let (left, why) = quiet_left(agent, now + Duration::from_secs(5)).expect("quiet after a no");
        assert!(why == Quiet::Declined && left > 100 && left <= approvals::DENIAL_QUIET.as_secs() + 1, "{left}");
        assert!(quiet_left("hermes:test-1672-other", now).is_none(), "another agent is not silenced");
        assert!(quiet_left(agent, now + approvals::DENIAL_QUIET + Duration::from_secs(1)).is_none(), "and it lapses");
        // The check comes before the card, the service check and the wait.
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        let body = production.split("fn send_asked(").nth(1).unwrap();
        assert!(body.find("quiet_left(").unwrap() < body.find("request_approval(").unwrap());
        assert!(body.contains("Quiet::Declined"), "a Denied outcome is remembered");
    }

    /// Round 3: a card that expired unanswered quiets the agent for five minutes, with a sentence that says so.
    #[test]
    fn an_unanswered_card_quiets_the_agent_for_five_minutes() {
        let agent = "hermes:test-1672-unanswered";
        let now = Instant::now();
        left_alone(agent, now, Quiet::Unanswered);
        let (left, why) = quiet_left(agent, now + Duration::from_secs(60)).expect("quiet");
        assert_eq!(why, Quiet::Unanswered);
        assert!(left > 230 && left <= UNANSWERED_QUIET.as_secs() + 1, "{left}");
        let said = quiet_sentence(left, why);
        assert!(said.contains("was not answered") && said.contains("more seconds") && said.contains("Nothing was sent"), "{said}");
        assert!(quiet_left(agent, now + UNANSWERED_QUIET + Duration::from_secs(1)).is_none());
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        assert!(production.contains("Some(Status::Pending) | Some(Status::Expired) | None => left_alone(&agent_name, Instant::now(), Quiet::Unanswered)"));
    }

    /// #1672 A: the service is checked before any card, and only the installed service is handed the
    /// mail, the grant and the token.
    #[test]
    fn only_the_installed_email_service_is_handed_anything_and_it_is_checked_first() {
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        assert!(production.contains(".expecting_installed_helper(EMAIL_SERVICE)") && production.contains("const EMAIL_SERVICE: &str = \"email-service\""));
        let body = production.split("fn send_asked(").nth(1).unwrap();
        assert!(body.find("service_is_up()").unwrap() < body.find("request_approval(").unwrap(), "no card for a mail that cannot go");
    }

    /// #1672 C: the shell's whole send fits inside what `yos` waits for, and that inside the bridge's.
    #[test]
    fn the_whole_send_fits_inside_what_the_callers_wait() {
        assert_eq!(LONGEST_SEND, Duration::from_secs(215));
        let yos = include_str!("../../../deploy/yantrik-os/yos");
        assert!(yos.contains("\"send_mail_asked\": 215"), "yos waits at least as long as the whole send, plus its margin");
    }

    /// #1672 D: only full bypass may go on without an id.
    #[test]
    fn a_not_needed_that_is_not_full_bypass_sends_nothing() {
        let production = include_str!("control_mail.rs").split("#[cfg(test)]").next().unwrap();
        assert!(production.contains("Some(\"not_needed\") if crate::mind_mode::current() == crate::mind_mode::Mode::Bypass => None"));
        assert!(production.contains("which only full bypass does"));
    }
}
