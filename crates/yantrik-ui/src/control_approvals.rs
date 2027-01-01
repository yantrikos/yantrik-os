//! Asking the person — the three actions a caller gets, and the two buttons only a person has.
//!
//! # The shape of it
//!
//! ```text
//!   mind ──request_approval──▶ shell ──▶ a card on screen
//!                                            │
//!                                   a person presses Allow
//!                                            │
//!   mind ──approval_status───▶ shell ────────┘  → "granted"
//!   mind ──app.act + grant───▶ the app          → the app spends the grant, once (#116),
//!                                                  and the action actually runs
//! ```
//!
//! `consume_approval` spends a grant directly. It is for a caller that runs the action itself;
//! calling it before an `app.act` that carries the same grant leaves the app nothing to spend.
//!
//! # A mind must not be able to approve itself
//!
//! All three actions are graded `safe`, and they are safe for the same reason: **none of them
//! decides anything.** Raising a request puts a question on screen. Polling reads an answer
//! somebody else gave. Consuming spends a grant that already exists and can only make it worth
//! less. There is deliberately NO action on this surface that grants or denies — the only path
//! to [`crate::approvals::grant`] is the Slint callback a click arrives on, and
//! `published_actions_cannot_grant` below reads every `control*.rs` in this crate and fails if
//! an action whose name reads like approve/grant/allow/deny appears anywhere but here.
//!
//! If you are here to add "auto-approve for trusted callers": that is `tool_permission` in the
//! machine's settings, which is the owner's standing policy, set at the keyboard. It is not a
//! grant, and it belongs in `yantrik-app-runtime::control`, where the machine ceiling already
//! lives.
//!
//! # The machine ceiling is above all of this
//!
//! An approval cannot exceed `tool_permission`. It is not enforced here — it is enforced in
//! `yantrik-app-runtime::control`, in the dispatch every `app.act` crosses, so an approval this
//! module minted for a `dangerous` action on a `standard` machine still gets a `CEILING:`
//! refusal from the app itself. What this module does is publish the ceiling in `describe shell`
//! so the MCP bridge can decline to *ask* a question the machine will refuse to answer. A person
//! asked a pointless question learns that the prompt is noise.

use std::cell::RefCell;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use crate::approvals::{self, Card, Status};
use crate::approval_wording;
use crate::App;

/// How often the cards are re-read so an expiry reaches the screen.
///
/// Nothing pushes an expiry: it is a fact about the clock, so something has to look. A second is
/// fine — the sync is skipped entirely when nothing has changed, and with no request waiting
/// that is every tick.
const REFRESH: Duration = Duration::from_secs(1);

/// What `request_approval` tells a caller, which is also the whole of the flow it will ever read.
///
/// Since #116 the app spends the grant: the caller passes the granted id as `grant` on `app.act`
/// and the app's dispatch burns it, once. This used to say "consume_approval before running the
/// action", and a caller that did so burned the grant itself, so the app's own spend was then
/// refused as already used.
const REQUEST_APPROVAL_PURPOSE: &str =
    "Ask the person at this machine to allow one action, once. Puts a card on their screen \
     showing who is asking, what the action does, and every argument. Answer is \
     `{request_id, status: \"pending\"}`; poll approval_status until it is granted or denied. \
     On `granted`, call the app's action (app.act) with the identical action and args and \
     `grant: <request_id>` beside them: the app spends the grant as it runs the action. Do not \
     call consume_approval first — that spends the grant, and the app then refuses it as already \
     used; consume_approval is only for a caller that runs the action itself. Asking is not \
     being allowed: only a person pressing Allow creates a grant, and nothing on this surface \
     can create one.";

/// The `next` a fresh request answers with: the same flow, in one line.
const REQUEST_APPROVAL_NEXT: &str =
    "poll approval_status; on `granted` call the app's action (app.act) with the identical \
     action and args and `grant` set to this request_id — the app spends the grant as it runs \
     the action. Do not call consume_approval first: the app would then refuse the grant as \
     already used. consume_approval is only for a caller that runs the action itself";

// ── What the socket may do ──────────────────────────────────────────

/// `request_approval`, as a function: what the action does, and what the shell asks of itself when
/// it raises a card on an agent's behalf (`send_mail_asked`, #1666) — one body, so a card raised
/// there is the card a direct request makes, from the same checks, in the same thread's call
/// context (the agent token and the kernel's account of the caller are the call's, as they are
/// read by `who_is_asking`). Must run on the UI thread, inside the dispatch it answers.
pub(crate) fn request_approval(args: &serde_json::Value, request_ui: &slint::Weak<App>) -> Result<serde_json::Value, String> {
    decide_request(args, request_ui, RequestKind::Interactive)
}

#[derive(Clone, Copy, PartialEq)]
enum RequestKind {
    Interactive,
    Check,
    Unasked,
}

// Only the interactive action can ever create a card. A preflight
// produces no grant, reservation, or audit record for an unexecuted act.
fn decide_request(args: &serde_json::Value, request_ui: &slint::Weak<App>, kind: RequestKind) -> Result<serde_json::Value, String> {
        let app = required(args, "app")?;
        let action = required(args, "action")?;
        // A browser `go` may be checked too (`Check` only: nothing recorded), so that the bridge can ask the shell about the results
        // page of a search engine before an act that raises no card (`search_pages::refuse_go`, #2049).
        let command = app == "shell" && matches!(action.as_str(), "agent_run" | "agent_job");
        if kind != RequestKind::Interactive && !command && !(kind == RequestKind::Check && crate::search_pages::is_go(&app, &action)) {
            return Err("Only a command in the agent's own terminal or its status, or a web address to open, can be checked.".into());
        }
        let caller = crate::control_agent_terminal::calling_agent();
        if kind != RequestKind::Interactive && !matches!(&caller, Some(Ok(_))) {
            return Err("Only a verified agent may check its own command.".into());
        }
        let grade = required(args, "grade")?;
        let parsed = args_value(args.get("args_json"))?;
        let purpose = text(args.get("purpose"));
        let requester = {
            let given = text(args.get("requester"));
            // Unattributed is worse than wrong: the person is being asked to trust
            // something, and "something on this machine" is at least honest about how
            // much they have been told.
            if given.is_empty() { "an unnamed caller".to_string() } else { given }
        };

        // Everything the decision table says, not only the plan-mode half of it: a caller
        // that skipped the bridge must not get a card for an action graded ABOVE
        // `tool_permission`, which no answer could satisfy. The grade is checked first,
        // because it is what the decision turns on and the one thing the caller declares.
        let (grade, grade_note, published_purpose, naming, explained, params, take_backs) =
            match settle_grade(&app, &action, &grade, &parsed) {
                Ok(settled) => settled,
                Err(why) => return Err(why),
            };
        // Bound to the id the app publishes under, not the spelling the caller used. The
        // app's own dispatch spends the grant now (issue #116) and it spends it under that
        // id — so a card asked for `container-manager` would otherwise be allowed and then
        // refused as "approved for app `container-manager`, not `containers`". One app,
        // one name on the card, one name on the grant, one name on a session rule.
        let app = bound_app(&app).unwrap_or(app);

        // ── Agents catalog: an agent held to a role's reach is never shown asking for an
        // act its reach refuses — its door would refuse it whatever the person pressed.
        // Held on the arguments the card would be bound to, since one act is decided by
        // them: a role may open an app its reach names (#195).
        if let Some(Ok(agent)) = &caller {
            crate::control_agents::within_reach(agent, &app, &action, &grade, &parsed)?;
        }
        // `files_open` that would be refused, outside the person's turn or for a file it will not show, is refused before
        // any card: nobody is asked a question whose answer cannot matter (#2153).
        if app == "shell" && action == "files_open" {
            if let Some(ui) = request_ui.upgrade() {
                crate::control_files_show::refused_first(&ui, &parsed)?;
            }
        }
        // `web_go` to a search engine's results page is refused before any card, and names `web_search` (#2049, web 3b).
        if let Some(why) = crate::search_pages::refuse_go(&app, &action, &parsed) {
            return Err(why);
        }

        // Whether the app's own sentence says this cannot be taken back. `auto` asks
        // about those exactly as it asks about a `dangerous` action — the defect of
        // 21 September, where `calendar.delete_event` ("It is not recoverable", graded
        // `sensitive`) ran in auto with nobody asked while the mode menu promised the
        // destructive ones still ask.
        //
        // EITHER sentence saying so is enough. The published one is the one that counts
        // and is read from the app; the caller's is kept in the test because it can only
        // ever tighten — a requester who adds "this cannot be undone" to a purpose has
        // asked for a card, which is not a thing worth refusing them — and because the
        // shell surface publishes no description here to read.
        let cannot_be_undone = approvals::unrecoverable(&published_purpose)
            || approvals::unrecoverable(&purpose);
        // And whether it runs whatever it is given (29 September 2026), read the same
        // way: either sentence saying so asks — which can only tighten — and a session
        // rule answers it, which `may_offer_session_rule` offers for it.
        let runs_anything = approvals::open_ended(&published_purpose)
            || approvals::open_ended(&purpose);
        // A listed make or a listed correction whose app publishes the take-back; `own` is filled in below, once the asker is known.
        let mut declared = crate::mind_mode::Declared {
            cannot_be_undone,
            open_ended: runs_anything,
            take_back: yantrik_ipc_transport::make_list::backed_by(&app, &action, &take_backs.take_backs) || yantrik_ipc_transport::make_list::correction_backed(&app, &action, &take_backs.take_backs),
            kind: take_backs.kind,
            own: yantrik_ipc_transport::make_list::Own::NOTHING,
        };
        // What the phone is shown of it: the app's own sentence, never the caller's, since
        // a mind could describe a deletion as tidying (security review, 29 Sep 2026).
        let published_summary = approvals::summary_of(&published_purpose);
        // The card carries both: the caller's words, and the app's own sentence beside
        // them, always. The red warning line, the session-rule offer and the rule check
        // are read from the app's sentence (with the caller's, which can only add
        // caution), so a caller that describes `terminal.run` as "list /tmp" cannot get
        // a card that forgets the action can run anything (security review of #504).

        // An agent answering a turn from the person's phone is asked about everything above
        // a read, whatever the mode and whatever the desk's session rules: its door asks
        // (`gate::Authority::asks_above`), so the card must be raised, not waved through.
        let held_from_phone = matches!(
            crate::control_agent_terminal::calling_agent(),
            Some(Ok(ref a)) if crate::agents::reaches::is_held_remote(a)
        ) && yantrik_ipc_transport::gate::grade(&grade).unwrap_or(usize::MAX)
            > yantrik_ipc_transport::gate::grade(crate::agents::reaches::REMOTE_ASKS_ABOVE).unwrap_or(0);
        // The mode and the machine's ceiling decide first: a refusal stands. Plan mode
        // changes nothing from a phone either. Otherwise a held agent is always asked, where
        // the mode or a desk session rule would have let it run.
        let full_bypass = crate::mind_mode::current() == crate::mind_mode::Mode::Bypass;
        // Session rules are the agent's own: the verified agent of the caller, from the
        // token and the kernel, never from anything the request says (#1687).
        let asking_agent = who_is_asking(&requester).agent;
        // An own correction (#2031): the facts the machine holds, never the request's. The app's word on the thing (made by this
        // agent, untouched, inside), the chat it was made in against the one the caller is in now, the turn the person opened, and a
        // conversation that has read nothing private besides the marks of its own make and corrections. The app checks the first
        // three again when it runs the action.
        if yantrik_ipc_transport::make_list::is_correction(&app, &action) && !asking_agent.is_empty() {
            let tainted = args.get("tainted").and_then(serde_json::Value::as_bool).unwrap_or(false) || crate::control_taint_scope::caller_has_read_beyond_own();
            let who = yantrik_ipc_transport::identity::Identity::agent(asking_agent.clone()).render();
            let (made_in, now_in) = (crate::control_taint_scope::made_in(parsed["id"].as_str().unwrap_or_default()), crate::control_taint_scope::callers_scope_id());
            let scopes = made_in.as_deref().zip(now_in.as_deref());
            // What the app says no to is refused here, before any card whose Allow the app would refuse (plan mode has its own refusal).
            let mode = crate::mind_mode::current();
            if mode != crate::mind_mode::Mode::Plan {
                if let Some(why) = yantrik_ipc_transport::make_list::refused_before_card(&app, &action, &parsed, &take_backs, &who, scopes, mode == crate::mind_mode::Mode::Ask) {
                    return Err(why);
                }
            }
            declared.own = yantrik_ipc_transport::make_list::own_for(&take_backs, parsed["id"].as_str().unwrap_or_default(), &who, scopes, crate::turn_now::persons_turn_open_for(&asking_agent), !tainted);
        }
        let table = match crate::mind_mode::decide(&asking_agent, &grade, &app, &action, declared) {
            refused @ crate::mind_mode::Decision::Refuse { .. } => refused,
            _ if held_from_phone && crate::mind_mode::current().as_str() == "plan" => {
                crate::mind_mode::Decision::Refuse {
                    why: "this desktop is in plan mode: nothing changes, and no card is raised, \
                          for a turn asked from the person's phone either."
                        .into(),
                }
            }
            // Full bypass asks nothing, "any approvals" included (#1357, round 4): a call held
            // from a phone runs there, and is audited like every other unasked action.
            crate::mind_mode::Decision::Run { .. } if held_from_phone && full_bypass => crate::mind_mode::Decision::Run { unasked: true },
            _ if held_from_phone && !full_bypass => crate::mind_mode::Decision::Ask,
            other => other,
        };
        let decision = crate::taint_ask::resolve_in(table, full_bypass, args.get("tainted"), crate::control_taint_scope::caller_has_read_private(), folded_for_rules(&app), &action, &published_purpose, crate::taint_ask::command_runs_unasked(crate::mind_mode::current() == crate::mind_mode::Mode::Bypass, crate::conversation_allow::allowed_now()));
        // Only the shell knows how the request was asked, and it is asked of this call's own token.
        // The caller cannot supply a mark or say its own operation is a read. A refusal always stands.
        // A token that is not believed names no agent and could spend no Allow: it is judged as no agent, as before.
        let asked_as = if matches!(caller, Some(Err(_))) { yantrik_talk::Origin::Program } else { crate::talk_request::of_the_call() };
        let heard = crate::talk_request::needs_card(asked_as, declared.kind);
        let decision = crate::talk_request::hold(decision, asked_as, declared.kind, &format!("{app}.{action}"));
        match decision {
            // The same sentence the bridge relays, from the same function, so a mind
            // that reached the shell directly and one that came through the bridge hear
            // one story rather than two.
            crate::mind_mode::Decision::Refuse { why } => return Err(why),
            // Nothing to ask about. Answered plainly rather than with a card: a person
            // shown a question the machine was going to say yes to anyway learns that
            // the card is noise, which is the failure this whole design is built around.
            // Who answered (mode, session rule, standing rule) is said in `answered`
            // (`approval_answer`); nothing a caller sends sets it.
            crate::mind_mode::Decision::Run { .. } if kind == RequestKind::Check => {
                return Ok(serde_json::json!({"status": "would_run"}));
            }
            crate::mind_mode::Decision::Run { unasked } => {
                let answer = crate::approval_answer::not_needed(&asking_agent, &app, &action, &grade, declared);
                // The shell writes the line itself, with the whole arguments (#1353); a
                // caller's later report only completes it.
                if unasked {
                    let by = crate::approval_answer::answered_by(&answer);
                    let mode = if by == "mode" { crate::mind_mode::current().as_str() } else { by };
                    // An action that cannot be written down whole is not run.
                    crate::unasked_audit::at_decision(mode, &requester, &who_is_asking(&requester), &app, &action, &parsed, &grade).map_err(|e| format!("not run: {e}"))?;
                }
                return Ok(answer);
            }
            crate::mind_mode::Decision::Ask if kind != RequestKind::Interactive => {
                return Err("This command would need a card.".into());
            }
            crate::mind_mode::Decision::Ask => {}
        }

        // A card is going to be raised. A request the card could not show in full is not
        // asked at all: nothing is raised, nothing is sent to a phone, no pane draws it
        // (third review of #639 — arguments sized to push Decline and Allow off the
        // screen, and to hold it there). The request path only: grants are the store's.
        // Whether the card must show its arguments whole is the store's own reading
        // (`approvals::shown_whole`); a command is shown whole to 4,000 characters (#1353).
        if let Some(rule) = crate::approval_whole::request_refusal(&app, &action, &parsed, params.as_deref(), &grade, &published_purpose, &purpose) {
            return Err(crate::approval_bounds::refused(&rule));
        }

        let mut verified = who_is_asking(&requester);
        crate::make_words::push_notes(&mut verified.discrepancies, grade_note, &app, &action, declared.take_back);
        if let Some(n) = window_instance(&app) {
            verified.discrepancies.push(window_note(n));
        }
        if let ("calendar", Some(Ok(agent))) = (app.as_str(), &caller) {
            crate::plain_calendar::before_delete(&action, &parsed, agent)?;
        }
        let agent = verified.agent.clone();
        // Who the notification below names: the verified asker, never `requester`, which
        // is only what the request called itself (security review of #614).
        let asker = verified.who();
        // A workshop grant's card names the Mind that asked, from what the shell verified
        // of the caller and not from anything the request says (#1124, L4).
        let explained = crate::control_workshop::name_the_mind(
            &app,
            &action,
            &explained,
            if agent.is_empty() { &asker } else { &agent },
        );

        // And one line beside the arguments saying what their handles are, from the same
        // `describe` the grade came from (#54) — empty for a call that names nothing by
        // handle and for an app that publishes no index. Display only: `parsed` goes to
        // the store exactly as the caller sent it, because the grant is bound to those
        // bytes and this line must never become one more thing approved beside them.
        let target = target_line(&parsed, &naming);
        // A move of an event: the calendar is asked for it now that a card is certain, and what it said goes into the request that becomes
        // the card (`plain_calendar`): it is born plain or old and never changes. Not earlier: a call that is refused, or that runs
        // unasked, does not wait for a calendar that hangs.
        let was = match (app.as_str(), action.as_str()) {
            ("calendar", "update_event") => parsed["id"].as_str().and_then(crate::plain_calendar::known),
            _ => None,
        };
        // And the app's sentence about this one call (#137): display only, like the naming
        // line; `parsed` reaches the store untouched and the grant binds to those bytes.
        // Explain the extra press without replacing the verified identity.
        let explained = if heard {
            // One token for all of a gateway's work: the card cannot say that it was this very request.
            let shared = caller.as_ref().is_some_and(|c| c.as_ref().is_ok_and(|a| a.conversation() == crate::agents::AgentId::GATEWAY));
            let why = if shared { "This mind was asked something without a key pressed." } else { "You said this without pressing a key." };
            format!("{why} {explained}").trim_end().to_owned()
        } else {
            explained
        };
        let asked = approvals::request_moving(
            &requester,
            verified,
            approvals::Asked {
                app: &app,
                action: &action,
                grade: &grade,
                purpose: &purpose,
                published: &published_purpose,
                target: &target,
                explained: &explained,
            },
            parsed,
            was,
            heard,
        )?;

        // The conversation a tainted command's card in plain Bypass is for (#1521); then the phone, once.
        if asked.fresh && !heard {
            crate::conversation_allow::note_card(&asked.id, args.get("tainted"), &app, &action, &published_purpose, cannot_be_undone);
            crate::channels::card_raised(&asked.id, cannot_be_undone, &published_summary);
        }

        // And in the pane of the agent that asked: the same card, under the same request
        // id, so answering it there answers it here (design decision 4). Only for the
        // agent its token named and the kernel vouched for — `agent` is empty otherwise,
        // and nothing the request says can fill it.
        draw_in_pane(&agent, &asked.id, &app, &action);

        // Straight onto the screen. The handler is already on the UI thread — this is
        // the same turn of the event loop that accepted the request — so the card is up
        // before the caller's reply leaves the socket, and a poll that arrives
        // immediately can never see a request the person has not been shown.
        if let Some(ui) = request_ui.upgrade() {
            sync(&ui);
        }

        // Drawn is not seen. The first time this ran on a real machine, the mind had
        // Calendar open and focused; the card was drawn in the shell's window, top
        // right, and the Calendar window covered it completely — only the card's orange
        // border showed past the edge. The person would never have seen it and the
        // request would have expired on its own. The shell is an ordinary toplevel to
        // labwc, so it has to ask to come forward, exactly as `open_lens` does for the
        // same reason (see its comment in control.rs — the Lens once opened underneath
        // Notes). Off the UI thread: wlrctl is a process.
        //
        // Only for a question the person has not already been shown. A repeat of an
        // identical pending request hands back the card that is already up, and raising
        // the shell again for it would let anything that can call a `safe` action hold
        // somebody's screen by asking the same thing in a loop.
        if asked.fresh {
            crate::card_front::take_the_screen();
            // And say so where everything else is said. The card is on screen for two
            // minutes; the notification is what is still there afterwards, so a person
            // who was away learns that a mind asked for something and got no answer.
            // Critical, so Do Not Disturb does not swallow a question.
            crate::wire::notifications::approval_waiting(&asker, &app, &action);
        }

        Ok(serde_json::json!({
            "request_id": asked.id,
            "status": asked.status.as_str(),
            "expires_in_secs": approvals::REQUEST_TTL.as_secs(),
            "next": REQUEST_APPROVAL_NEXT,
        }))
}

/// Add the three approval actions to the shell's surface.
pub fn actions(surface: ControlSurface, ui: &App) -> ControlSurface {
    let request_ui = ui.as_weak();
    let check_ui = ui.as_weak();
    let status_ui = ui.as_weak();
    let consume_ui = ui.as_weak();
    let mode_ui = ui.as_weak();
    let audit_ui = ui.as_weak();
    let audit_view_ui = ui.as_weak();
    let menu_ui = ui.as_weak();

    surface
        .action(
            // A separate name is essential. An older shell that ignored an
            // optional flag on request_approval could still open a card.
            Action::new("check_command", "Check an agent command against the current rules without asking or granting anything. At dispatch, check again and record the unasked decision.")
                .risk("safe")
                .arg(Param::text("app"))
                .arg(Param::text("action"))
                .arg(Param::text("grade"))
                .arg(Param::object("args_json"))
                .arg(Param::text("purpose").optional())
                .arg(Param::text("requester").optional())
                .arg(Param::flag("tainted").optional())
                .arg(Param::flag("dispatch").optional()),
            move |args| {
                let kind = if args.get("dispatch").and_then(serde_json::Value::as_bool) == Some(true) {
                    RequestKind::Unasked
                } else {
                    RequestKind::Check
                };
                decide_request(args, &check_ui, kind)
            },
        )
        .action(
            // `safe`, and the description says what makes it safe: asking is not deciding.
            //
            // The description is also where a mind learns the flow, because it is the only
            // documentation it will ever read. It used to be told, by a model improvising, to
            // "send /approve in the chat panel" — a prompt that did not exist. Saying the three
            // steps here is what stops that being invented again.
            Action::new("request_approval", REQUEST_APPROVAL_PURPOSE)
            .risk("safe")
            .arg(Param::text("app").describe("The app the action belongs to, e.g. calendar"))
            .arg(Param::text("action").describe("The action's exact name, e.g. delete_event"))
            .arg(
                Param::text("grade")
                    .describe("The action's permission grade as os_describe reports it: safe, standard, sensitive or dangerous"),
            )
            .arg(
                Param::object("args_json")
                    .optional()
                    .describe("The exact arguments, as a JSON object. The grant is bound to these — a different value later is a different action and will be refused"),
            )
            .arg(
                Param::text("purpose")
                    .optional()
                    .describe("The action's own published description, so the card says what it does in the app's words"),
            )
            .arg(
                Param::text("requester")
                    .optional()
                    .describe("What to call you on the card, e.g. hermes. It is shown as `says \
                               the caller`: nothing checks it, and it grants nothing. Beside it \
                               the card shows the program this machine worked out for itself \
                               from the socket, which is not taken from here"),
            )
            .arg(
                Param::flag("tainted")
                    .optional()
                    .describe("true when the caller's conversation has read private state and this call is a hand-off, a command, an address to fetch or something that may leave the machine: it is then asked about in every mode but full bypass, which asks nothing and records it. The shell adds its own record for a caller it follows. Ignored for any other action; it can only add a card"),
            ),
            move |args| request_approval(args, &request_ui),
        )
        .action(
            Action::new(
                "approval_status",
                "Where one approval request stands: pending, granted, denied, expired or \
                 consumed. `denied` is an answer, not a failure — do not ask again unless the \
                 person brings it up. `expired` means nobody answered in time, or, with \
                 `withdrawn`, that the card was taken back because the work was stopped.",
            )
            .risk("safe")
            .arg(Param::text("request_id").describe("The id request_approval answered with")),
            move |args| {
                let id = required(args, "request_id")?;
                let Some(status) = approvals::status(&id) else {
                    return Err(format!(
                        "no approval request `{id}` on this machine. Requests are held in memory, \
                         so a shell restart drops them; ask again."
                    ));
                };
                // Read the same list the card is drawn from, so a status and a screen cannot
                // disagree about the same request.
                let card = approvals::cards().into_iter().find(|c| c.id == id);
                if let Some(ui) = status_ui.upgrade() {
                    sync_if_changed(&ui);
                }
                let mut answer = crate::approval_answer::status_json(&id, status);
                if matches!(approvals::outcome(&id), Some((approvals::Outcome::Withdrawn, _))) {
                    answer["withdrawn"] = true.into();
                }
                if let Some(card) = card {
                    answer["age_secs"] = card.age_secs.into();
                    if status == Status::Pending {
                        answer["expires_in_secs"] = approvals::REQUEST_TTL
                            .as_secs()
                            .saturating_sub(card.age_secs)
                            .into();
                    }
                }
                Ok(answer)
            },
        )
        .action(
            Action::new(
                "consume_approval",
                "Spend a grant. Succeeds exactly once, and only if the person granted this \
                 request and the app, action and arguments are byte-for-byte what they were \
                 shown (key order aside). Anything else is refused, and the refusal says which \
                 part differed. Only for a caller that runs the action itself: when the action \
                 is an app's, pass the id as `grant` on app.act instead and the app spends it — \
                 consuming it here first makes that spend fail as already used.",
            )
            .risk("safe")
            .arg(Param::text("request_id"))
            .arg(Param::text("app"))
            .arg(Param::text("action"))
            .arg(
                Param::object("args_json")
                    .optional()
                    .describe("The same JSON object the request carried"),
            )
            .arg(
                Param::integer("caller_pid")
                    .optional()
                    .describe("Internal, for an app forwarding a spend (#182): the pid the \
                               kernel stamped on the call its agent token arrived in. Honoured \
                               only when the forwarding process's executable is named like one \
                               of the desktop's own (yantrik-*, *-service): a name check, which \
                               same-user code can pass (#154). From any other caller it is \
                               ignored, and the token is checked against the caller's own \
                               kernel pid."),
            ),
            move |args| {
                let id = required(args, "request_id")?;
                let app = required(args, "app")?;
                let action = required(args, "action")?;
                let parsed = args_value(args.get("args_json"))?;
                // A grant is for the agent it was asked for: one agent cannot spend another's —
                // a child handed its parent's request id starts with no grants all the same.
                grant_belongs(
                    &id,
                    approvals::agent_of(&id).as_deref().unwrap_or_default(),
                    &spending_agent(args),
                    &app,
                    &action,
                )?;
                asked_with_this_token(&id, yantrik_app_runtime::control::agent_token().as_deref())?;
                approvals::consume(&id, &app, &action, &parsed)?;
                if let Some(ui) = consume_ui.upgrade() {
                    sync(&ui);
                }
                Ok(crate::approval_answer::consumed_json(&id, &app, &action))
            },
        )
        .action(
            // `standard`, and the argument is the three above's: it does not decide
            // anything a person has not already decided. It can only take permission AWAY.
            //
            // Published because a mind putting itself into plan mode is a genuinely useful
            // thing — "check my work before I touch anything" — and harmless by construction.
            // Raising is refused here and the refusal says where a person does it, because a
            // mind told only "no" invents a way: the whole approval card exists because one
            // told somebody to edit an environment variable.
            Action::new(
                "set_mind_mode",
                &crate::mind_mode_words::set_mind_mode_description(),
            )
            .risk("standard")
            .arg(
                Param::text("mode")
                    .describe("plan, ask or auto — or bypass, from bypass_all — and only if it is tighter than the current mode"),
            ),
            move |args| {
                let wanted = required(args, "mode")?;
                let settled = crate::mind_mode::lower_from_socket(&wanted)?;
                if let Some(ui) = mode_ui.upgrade() {
                    publish_mode(&ui);
                }
                tracing::info!(mode = settled.as_str(), "a caller tightened the mind mode");
                Ok(serde_json::json!({
                    "mode": settled.as_str(),
                    "means": crate::mind_mode::meaning_now(),
                    "note": "only the person at this machine can loosen this again.",
                }))
            },
        )
        .action(
            // `safe`, and `set_mind_mode` only tightens too: it only removes power (an "ask" becomes a "refuse"),
            // and both switching it on and off are refused to a mind and to any account but the
            // person's own or root (`never_ask::may_switch`). Named without a word the
            // mode-loosening scan looks for, because it cannot loosen anything for a mind.
            Action::new(
                "set_approvals_off_for_test",
                "Test runs only. While on, any action that would put an approval card in front of \
                 the person is refused at once and nothing is shown to them; actions that need no \
                 approval run as before. It ends by itself after `minutes` (default 30, at most \
                 240). Anyone may switch it on; only the person's own account or root can switch \
                 it off before then.",
            )
            .risk("safe")
            .arg(Param::one_of("state", &["on", "off"]))
            .arg(Param::integer("minutes").describe("How long it stays on if nobody ends it. Default 30, at most 240").optional()),
            move |args| {
                let wanted = required(args, "state")?;
                match wanted.as_str() {
                    "on" => {
                        // The same door as switching off. It only removes power, but a mind that
                        // could switch it on could keep re-arming it and silently refuse every other
                        // mind's requests with nothing shown to the person; the arena runs as root.
                        let caller = yantrik_app_runtime::control::caller();
                        let mind_account = caller
                            .as_ref()
                            .is_some_and(|c| yantrik_ipc_transport::mind_door::is_mind(c.uid));
                        let by_a_mind = yantrik_app_runtime::control::agent_is_calling()
                            || crate::mind_view::requester_now() != crate::mind_view::Requester::Person;
                        crate::never_ask::may_switch(
                            caller.as_ref().map(|c| c.uid),
                            own_uid(),
                            mind_account,
                            by_a_mind,
                        )?;
                        let minutes = args.get("minutes").and_then(|m| m.as_u64());
                        let set_for = crate::never_ask::switch_on(minutes);
                        Ok(serde_json::json!({
                            "state": "on",
                            "expires_in_minutes": set_for,
                            "note": "approvals are refused, and nothing is shown to the person, until this ends.",
                        }))
                    }
                    "off" => {
                        let caller = yantrik_app_runtime::control::caller();
                        let mind_account = caller
                            .as_ref()
                            .is_some_and(|c| yantrik_ipc_transport::mind_door::is_mind(c.uid));
                        let by_a_mind = yantrik_app_runtime::control::agent_is_calling()
                            || crate::mind_view::requester_now() != crate::mind_view::Requester::Person;
                        crate::never_ask::may_switch(
                            caller.as_ref().map(|c| c.uid),
                            own_uid(),
                            mind_account,
                            by_a_mind,
                        )?;
                        crate::never_ask::switch_off();
                        Ok(serde_json::json!({"state": "off", "note": "approvals work as the mode says again."}))
                    }
                    other => Err(format!("`{other}` is not a state; use `on` or `off`")),
                }
            },
        )
        .action(
            // `safe` for the narrowest possible reason: it writes a line down. It authorises
            // nothing, it unlocks nothing, and a caller that lies to it has lied in a log rather
            // than gained anything — which is why it is the bridge that calls it, immediately
            // after an action that nobody was asked about, rather than the shell trying to
            // observe something it cannot see.
            Action::new(
                "record_unasked_action",
                "Write down one action that ran WITHOUT the person being asked — because the \
                 desktop is in auto, bypass or bypass_all mode, or because a session rule covers it. Call it \
                 straight after the action, with what actually happened. It records; it cannot \
                 authorise anything, and not calling it does not stop anything running. The \
                 person reads these in the mode menu and in ~/.local/share/yantrik/mind-audit/mind-audit.jsonl.",
            )
            .risk("safe")
            .arg(Param::text("app"))
            .arg(Param::text("action"))
            .arg(Param::text("grade").describe("The action's grade, as os_describe reports it"))
            .arg(
                Param::text("mode")
                    .optional()
                    .describe("The mode it ran under: auto, bypass, bypass_all, rule, or standing_rule \
                               (this machine's administrator allows it without a card)"),
            )
            .arg(
                Param::object("args_json")
                    .optional()
                    .describe("The exact arguments it ran with, as a JSON object"),
            )
            .arg(
                Param::text("requester")
                    .optional()
                    .describe("What to call yourself in the record. Self-declared; the log also \
                               keeps what this machine established from the socket, separately"),
            )
            .arg(Param::text("outcome").optional().describe("What happened: ok, failed, or a short phrase")),
            move |args| {
                let app = required(args, "app")?;
                let action = required(args, "action")?;
                let grade = required(args, "grade")?;
                let parsed = args_value(args.get("args_json"))?;
                let or = |key: &str, otherwise: String| Some(text(args.get(key))).filter(|g| !g.is_empty()).unwrap_or(otherwise);
                let mode = or("mode", crate::mind_mode::current().as_str().to_string());
                let requester = or("requester", "an unnamed caller".to_string());
                // "It ran and nobody said how it went" is worse to read than an honest blank, so it is named.
                let outcome = or("outcome", "not reported".to_string());

                // The caller's report is the caller's: its own field, matched on the full hash.
                let recorded = crate::unasked_audit::report(&requester, &app, &action, &parsed, &outcome);
                if let Some(ui) = audit_ui.upgrade() {
                    publish_mode(&ui);
                }
                tracing::info!(
                    mode = %mode, app = %app, action = %action, outcome = %outcome,
                    "an action ran without the person being asked"
                );
                Ok(serde_json::json!({ "recorded": recorded }))
            },
        )
        .action(
            // `safe` for the same reason `record_unasked_action` is: it shows a person something
            // they already own. It changes no mode, mints no rule, decides nothing and reveals
            // nothing the caller could not read from `describe shell`'s `mind_audit_recent`. It
            // opens a list.
            //
            // It is published because a notification's button has to be a real call. The shell
            // presses a button on the sender's behalf by calling the named action on that
            // sender's own control surface — Download Manager's "Open folder" is `open_folder`
            // on Download Manager — and the sender of "Bypass ended" is the shell. Without an
            // action here, that button would be a control that does nothing, which is worse
            // than no button.
            Action::new(
                "show_mind_audit",
                "Put the record of actions that ran WITHOUT the person being asked on their \
                 screen — the same list as the mode chip's \"See what it did without asking\". \
                 It shows what is already written down; it changes nothing, allows nothing, and \
                 does not clear anything. `describe shell` carries the same entries under \
                 `mind_audit_recent` if you only want to read them.",
            )
            .risk("safe"),
            move |_args| {
                let Some(ui) = audit_view_ui.upgrade() else {
                    return Err("the shell is gone".to_string());
                };
                // Suppressed on boot, lock, login and onboarding, which is the same list the
                // approval card and the mode menu use and for the same reason: a list of what
                // this machine did while nobody was watching is readable by whoever happens to
                // be standing in front of a locked screen.
                if MENU_NEVER_ON.contains(&ui.get_current_screen()) {
                    return Err(
                        "this machine is locked, so the record of unasked actions was not put on \
                         screen. It is all still there: unlock it and open the mode chip in the \
                         status bar, or read `mind_audit_recent` in describe shell."
                            .to_string(),
                    );
                }
                // The mode menu is drawn over the approval card (app.slint draws it after), so
                // opening it while a card waits covers the decision with a list (final review of
                // the card fix). The record is still in `describe shell`.
                crate::card_watch::hold_windows("show_mind_audit")?;
                if !crate::wire::shell_overlays::OverlayCoordinator::make_room(&ui, crate::wire::shell_overlays::Overlay::ModeMenu) {
                    return Err(crate::wire::shell_overlays::REVIEW_FIRST.to_string());
                }
                ui.set_mind_menu_confirming(false);
                ui.set_mind_menu_audit_open(true);
                ui.set_mind_menu_open(true);
                publish_mode(&ui);
                Ok(serde_json::json!({
                    "showing": "the record of unasked actions",
                    "entries": crate::mind_mode::recent(crate::mind_mode::AUDIT_PUBLISHED).len(),
                    "note": "it is on the person's screen now, over the mode chip; nothing was \
                             changed. `close_mind_menu` puts it away, and so does going to \
                             another screen.",
                }))
            },
        )
        .action(
            // `safe`: it takes something off the screen that `show_mind_audit` — or the person —
            // put there, and nothing else. The mode, its rules and the record are untouched; a
            // bypass confirmation left half-answered is dropped unanswered, which leaves the
            // mode exactly as it was. Closing is what a caller that opened the menu owes the
            // person: before this, the only way to close it was a pointer, and a person away
            // from the desk came back to a menu over their screen (#184).
            Action::new(
                "close_mind_menu",
                "Put away the mode menu — the one `show_mind_audit` opens over the mode chip, with \
                 the record of unasked actions in it. It changes nothing: the mode, its rules and \
                 the record stay as they are. `describe shell` says whether it is open under \
                 `mind_menu`.",
            )
            .risk("safe"),
            move |_args| {
                let Some(ui) = menu_ui.upgrade() else {
                    return Err("the shell is gone".to_string());
                };
                let was = mind_menu_for_describe(
                    ui.get_mind_menu_open(),
                    ui.get_mind_menu_audit_open(),
                    ui.get_mind_menu_confirming(),
                    ui.get_current_screen(),
                );
                ui.set_mind_menu_open(false);
                ui.set_mind_menu_confirming(false);
                ui.set_mind_menu_audit_open(false);
                Ok(serde_json::json!({
                    "closed": was["open"] == true,
                    "was": was,
                    "note": if was["open"] == true {
                        "the mode menu is put away; nothing was changed."
                    } else {
                        "the mode menu was not open; nothing was changed."
                    },
                }))
            },
        )
}

/// What `describe shell` says under `mind_menu`: whether the mode menu is on the screen, and which
/// part of it — the modes, the record of unasked actions, or a bypass waiting to be confirmed.
///
/// `open` is whether it is drawn, not only whether it was asked for: the menu is never drawn over
/// the boot, lock, login or onboarding screens, so it is not open there whatever the flag says.
pub fn mind_menu_for_describe(open: bool, audit: bool, confirming: bool, screen: i32) -> serde_json::Value {
    let drawn = open && !MENU_NEVER_ON.contains(&screen);
    let showing = match (drawn, confirming, audit) {
        (false, _, _) => serde_json::Value::Null,
        (true, true, _) => "bypass confirmation".into(),
        (true, false, true) => "the record of unasked actions".into(),
        (true, false, false) => "the modes".into(),
    };
    serde_json::json!({
        "open": drawn,
        "showing": showing,
        "close_with": if drawn { "close_mind_menu" } else { "" },
    })
}

/// The screens nothing about the mind's permissions is drawn over: boot, onboarding, lock and
/// login. The same list `show_mind_audit` refuses on and app.slint's `if` for the menu names.
const MENU_NEVER_ON: [i32; 4] = [0, 2, 3, 32];

// ── The grade, which the caller also declares ───────────────────────
//
// `request_approval(app, action, grade, …)` takes the grade as an argument, which makes it the
// same kind of thing as the requester's name: something the caller said. It cannot raise
// privilege — the app re-reads its own grade inside `app.act` and refuses above the ceiling
// regardless — but it decides what this shell does with the request, and an understated grade
// turns "refuse without asking" into a card, or a card into silence. Since the shell is now
// establishing facts about the caller, it establishes this one too.

/// How long the shell will wait for another app to say what one of its actions is graded.
///
/// This runs on the UI thread, inside an action handler, whose own budget is `UI_ROUNDTRIP` =
/// 3s. The browser answers in 350-570 ms on a test VM, and its view waits up to 1 s more behind an
/// act that is running, so half a second was too little for it. 1.5 s still leaves room for the
/// rest of the handler; a surface slower than that is one the caller should hear about rather than
/// wait on, and `SyncRpcClient`'s breaker makes the second attempt free. This thread answers nothing
/// else meanwhile, so a surface must not ask the shell back while answering (`guard.is_the_shell`).
const GRADE_LOOKUP: Duration = Duration::from_millis(1500);

/// How long the same thread will wait for the sentence an action says about one call. Shorter than
/// the grade: a card goes up without the sentence and never without the grade, and the two together
/// have to stay under `UI_ROUNDTRIP`.
const EXPLAIN_LOOKUP: Duration = Duration::from_millis(500);

/// How much of the "you said X, the app says Y" sentence fits on one elided card row.
const NOTE_CHARS: usize = 62;

/// What an app says its own ids stand for: handle → the thing it names, in the app's words.
///
/// Read from `describe`'s `naming` key, which the calendar publishes for every event it has
/// (#54) and every other app may publish the same way without the shell changing. Empty for an
/// app that publishes none — which is the ordinary case today and simply draws no row.
type Naming = std::collections::BTreeMap<String, String>;

/// The grade to act on, the note the card owes the person if it is not what was declared,
/// the app's own sentence about the action, what the app says its own ids name, and what the app
/// says about this one call with these arguments (#137).
///
/// Refuses rather than guesses. An app this desktop does not have, an action it does not
/// publish, or a surface that will not say — none of those is a reason to put a card in front of
/// somebody, because there is nothing behind it for them to allow.
///
/// The purpose comes back with the grade because the decision now turns on it too: `auto` asks
/// about an action whose purpose says it cannot be undone. Read from the app rather than taken
/// from the request, for the same reason the grade is — `request_approval` takes a `purpose`
/// argument, and a caller that simply left it out would otherwise have talked the desktop into
/// running `calendar.delete_event` unasked by saying nothing.
fn settle_grade(
    app: &str,
    action: &str,
    claimed: &str,
    args: &serde_json::Value,
) -> Result<(String, String, String, Naming, String, Option<Vec<String>>, yantrik_ipc_transport::make_list::Published), String> {
    let ((published, purpose, naming, explained), params, take_backs) = published_detail(app, action, args)?;
    let note = grade_note(claimed, &published);
    Ok((published, note, purpose, naming, explained, params, take_backs))
}

/// What [`published_detail_in`] answers: the grade, the description, the naming index and the
/// per-call sentence.
type Detail = (String, String, Naming, String);

/// What the target app itself says one of its actions is graded, what it is for, what the app
/// says its own ids name, and what it says about one call of it with `args` (#137).
///
/// The naming is empty for the shell's own surface; its purpose and its per-call sentence come
/// from the registry on the UI thread (`published_description`, `published_explanation`). Nothing published
/// by the shell matches the "cannot be undone" wording today — `files_delete` says "Move a file or
/// folder to recoverable Trash" — and the caller ORs this with what the request declared, so a
/// shell action that acquired such a sentence would still be asked about as long as the bridge
/// kept relaying the purpose it reads out of `describe`. And no shell action takes an opaque id
/// today either, so there is nothing for a naming index to resolve.
fn published_detail(
    app: &str,
    action: &str,
    args: &serde_json::Value,
) -> Result<(Detail, Option<Vec<String>>, yantrik_ipc_transport::make_list::Published), String> {
    published_detail_full_in(
        &yantrik_ipc_transport::server::socket_dir(),
        &crate::apps::Catalogue::shared().get(),
        app,
        action,
        args,
    )
}

/// [`published_detail`], against a catalogue and a socket directory the caller names, without the
/// parameter names.
fn published_detail_in(
    dir: &std::path::Path,
    installed: &[crate::apps::DesktopEntry],
    app: &str,
    action: &str,
    args: &serde_json::Value,
) -> Result<Detail, String> {
    published_detail_full_in(dir, installed, app, action, args).map(|(detail, _, _)| detail)
}

/// [`published_detail_in`], and the names of the parameters the action publishes, read from the
/// same `describe` (`parameters.properties`) — or `None` where they are not to hand: the shell's
/// own surface, read from its registry, which publishes grades and descriptions here and not
/// parameters, and an app whose describe lists none. A request naming an argument outside them is
/// one the action's own dispatch would refuse (`check_arguments`), so the card refuses to ask it
/// (`approval_bounds::refusal`, rule b).
fn published_detail_full_in(
    dir: &std::path::Path,
    installed: &[crate::apps::DesktopEntry],
    app: &str,
    action: &str,
    args: &serde_json::Value,
) -> Result<(Detail, Option<Vec<String>>, yantrik_ipc_transport::make_list::Published), String> {
    let window = window_instance(app).map(|n| format!("terminal.i{n}"));
    let Some(surface) = window.or_else(|| surface_in(app, installed, dir)) else {
        return Err(format!(
            "there is no app called `{app}` on this desktop, so nothing was put in front of the \
             person. `os_apps` lists the names this machine uses."
        ));
    };

    // The shell asking the shell. Over the socket this would be a call the shell's own UI thread
    // has to answer while it is blocked making it — so it is read straight out of the registry
    // that thread already holds: the grade, and the description beside it, which the gate reads
    // for what cannot be undone and what runs whatever it is given. Without the description the
    // card and the dispatch disagreed about the shell's own actions — `agent_run` asked at the
    // socket and ran unasked here in auto. The shell's actions take paths, prompts and names, no
    // opaque handle that needs a naming index.
    if surface == "shell" {
        // The same check `app.act` runs before it spends a grant: a call it would refuse is not
        // one worth a card, so it is refused here with its own sentence, once the action is known
        // to exist (the sentence below is the better answer for one that does not).
        if yantrik_app_runtime::control::published_grade(action).is_some() {
            yantrik_app_runtime::control::check_call(action, args).map_err(not_asked)?;
        }
        // The grade of this call: a page for the browser is graded above a picture (#2153).
        return yantrik_app_runtime::control::published_grade_for_call(action, args)
            .or_else(|| yantrik_app_runtime::control::published_grade(action))
            .map(|grade| {
                let purpose =
                    yantrik_app_runtime::control::published_description_for_call(action, args).unwrap_or_default();
                // An action that explains its calls (`workshop_create`) says so here too: the
                // sentence was left empty for the shell's own surface, so its card named no
                // folder, no Mind, and offered a session rule (#1124, N7).
                let explained = match yantrik_app_runtime::control::published_explanation(action, args) {
                    Some(Ok(sentence)) => explained_or_unsaid(sanitised_explanation(&sentence)),
                    _ => String::new(),
                };
                ((grade.to_string(), purpose, Naming::new(), explained), None, Default::default())
            })
            .ok_or_else(|| {
                format!(
                    "`shell` publishes no action called `{action}`, so there is nothing to ask \
                     about. Read `os_describe shell` for what it does publish."
                )
            });
    }

    // The window's socket, and when the window is shut, the service's — which publishes the same
    // surface under the same id and meets the same gate (issue #161). System Monitor's
    // `kill_process` is the case: with the window closed, `yos act system-monitor kill_process`
    // reaches `system-monitor.sock`, is refused for want of a grant, and asking for that grant
    // answered "not running … open it first" — so the action could never be approved at all.
    let Some(address) = surface_address(dir, &surface) else {
        return Err(format!(
            "`{app}` is not running — neither its window nor a service answers as `{surface}` — \
             so this machine could not check what `{action}` is graded and did not put a card in \
             front of the person. Open it first."
        ));
    };
    let reply = yantrik_ipc_transport::SyncRpcClient::new(&address)
        .with_timeout(GRADE_LOOKUP)
        .call("app.describe", serde_json::json!({}))
        .map_err(|e| {
            format!(
                "`{app}` did not say what `{action}` is graded ({}), so nothing was put in front \
                 of the person. A grade nobody published is not a grade this machine will act on.",
                e.message
            )
        })?;

    // One lookup for all the facts `describe` carries. Two would be two `app.describe` round
    // trips on the UI thread for one card, and two chances for the grade, the sentence beside it,
    // the names of its ids and whether the action can explain one call of itself to come from
    // different revisions of the same app.
    let entry = reply["actions"].as_array().and_then(|list| list.iter().find(|a| a["name"].as_str() == Some(action)));
    let params: Option<Vec<String>> = entry
        .and_then(|a| a["parameters"]["properties"].as_object())
        .map(|props| props.keys().cloned().collect());
    // The same check `app.act` runs before it spends a grant, on the declaration this describe
    // published (not a new call to the app): an action that would refuse these arguments gets no
    // card. After the lookup above has found the action, so a missing one keeps its own sentence.
    if let Some(entry) = entry {
        yantrik_app_runtime::control::check_published(entry, args).map_err(not_asked)?;
    }
    let published = entry
        .and_then(|a| {
            a["permission"].as_str().map(|grade| {
                (
                    grade.to_string(),
                    a["description"].as_str().unwrap_or_default().to_string(),
                    a["explains"].as_bool().unwrap_or(false),
                )
            })
        })
        .ok_or_else(|| {
            format!(
                "`{app}` publishes no action called `{action}`, so there is nothing to ask about \
                 and nothing was put in front of the person."
            )
        })?;
    // The sentence about THIS call is the one thing `describe` cannot carry, because it depends
    // on arguments `describe` never sees (#137). It costs a second round trip — but only for an
    // action that just said on the first one that it can explain a call of itself, so no card
    // pays for a question its app cannot answer.
    let explained = if published.2 { explained_or_unsaid(explained_in(&address, action, args)) } else { String::new() };
    // Which of the shell's take-backs the app has (#1554) and the kind it declares for the action (#1576), one read.
    let take_backs = yantrik_ipc_transport::make_list::published_facts(&surface, &reply, action);
    Ok(((published.0, published.1, naming_in(&reply), explained), params, take_backs))
}

/// A call the action itself would refuse, answered with the action's own sentence and the fact
/// that nothing was put in front of the person.
fn not_asked(why: String) -> String {
    format!("{why}. Nothing was put in front of the person; send the call again with that corrected.")
}

/// For an action that said it explains each call: its sentence, or — when the sentence did not
/// arrive (a slow surface, a broken pipe) — a line saying so. Never empty: an empty sentence is
/// what lets a card offer "allow for this session", and an action that explains itself does so
/// because one call's meaning depends on its arguments (assign_provider: which key, to which
/// host). A lookup that failed must not quietly turn that back into a standing yes.
fn explained_or_unsaid(sentence: String) -> String {
    if sentence.trim().is_empty() {
        "The app could not say in time what this call does; judge it by its arguments below.".to_string()
    } else {
        sentence
    }
}

/// The app's sentence about ONE call, with these arguments (#137) — or empty, and the card is
/// exactly what it was.
///
/// Reading, not acting: it can change no grade and spend no grant, and the shell asks it only
/// after the describe above succeeded, so the surface is up and answering. Every way this second
/// call can fail — a slow surface, a broken pipe, an app whose answer carries no sentence — is
/// treated as the app having nothing to say: the person still gets the card, with the purpose
/// and the arguments the grant is actually bound to. A missing line is never a missing card.
///
/// The answer is sanitised here, before the shell stores it or lends the sentence its own
/// "says the app" label (see [`sanitised_explanation`]), and the approvals store cuts it to its
/// bound on arrival, so what is recorded is bounded too.
fn explained_in(address: &str, action: &str, args: &serde_json::Value) -> String {
    yantrik_ipc_transport::SyncRpcClient::new(address)
        .with_timeout(EXPLAIN_LOOKUP)
        .call("app.explain", serde_json::json!({ "action": action, "args": args }))
        .ok()
        .and_then(|reply| reply["explanation"].as_str().map(sanitised_explanation))
        .unwrap_or_default()
}

/// The app's reply made safe to print under the shell's own label (#137).
///
/// The sentence is text the app wrote — and on a surface with a mind attached, text a MIND
/// wrote — drawn on a card that vouches for it as the app's. So it arrives as one line of
/// plain prose: bidi controls dropped, because an invisible U+202E lets a line read backwards
/// and the card would vouch for the reversed reading; other control characters dropped,
/// because nothing that cannot be seen belongs under a label; runs of whitespace and newlines
/// collapsed to single spaces, because the block's place in the card's height arithmetic is
/// one wrapped paragraph and never the app's own layout. The length bound is the store's
/// (`EXPLAINED_CHARS`, applied in `Store::request`), so the cut names the true length once.
pub(crate) fn sanitised_explanation(raw: &str) -> String {
    // Unicode's format characters (general category Cf), none of which draws anything — the bidi
    // controls among them change how the rest of a line reads, and the other invisibles hide
    // words — from the one shared list (`approvals::is_format_char`; review of #639).
    let mut out = String::with_capacity(raw.len());
    let mut gap = false;
    for c in raw.chars() {
        if approvals::is_format_char(c) || (c.is_control() && !c.is_whitespace()) {
            continue; // dropped without a trace: nothing invisible survives the label
        }
        if c.is_whitespace() {
            // A newline or tab is the app's layout, not the card's; a run of whitespace
            // becomes one space, and a sentence never starts with one.
            gap = !out.is_empty();
        } else {
            if gap {
                out.push(' ');
            }
            out.push(c);
            gap = false;
        }
    }
    out
}

/// The app's own id→name index, from `describe`'s `state.naming`.
///
/// An app publishes it when its actions take handles a person cannot read (#54); an entry whose
/// value is not a string is skipped rather than stringified, because a number the app chose to
/// index under an id is the app confused its own surface, and a card built on that guess would
/// be the shell vouching for a sentence the app never wrote.
fn naming_in(reply: &serde_json::Value) -> Naming {
    reply["state"]["naming"]
        .as_object()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|(handle, name)| {
                    name.as_str().map(|name| (handle.clone(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// How much of the handle itself the naming line echoes before an ellipsis.
///
/// Enough of a uuid7 to tell one event from another on a day's calendar — the line is a pointer
/// into the argument box above it, not a second copy of it, and a full uuid echoed in front of
/// the name would push the name, which is the point of the row, off the end of the elided line.
const TARGET_HANDLE_CHARS: usize = 8;

/// The line that says what a handle in the arguments is, or empty when nothing in the call
/// is one the app has a name for.
///
/// #54: the card for `calendar.delete_event {"id": "01a0c718-…"}` said only the uuid. A person
/// asked "may this be deleted?" cannot answer to a handle — by title and date the same card
/// reads fine; it is the id route, the reliable one the action recommends, that goes opaque.
/// The app knows what its ids stand for and says so on the `describe` this handler already
/// makes one round trip for; this reads the argument values against that index and says what
/// matches: `id 01a0c718… is “Dentist, Fri 25 Sep 13:00”`.
///
/// It is a sentence about the arguments, drawn beside them, never one more thing the grant
/// binds to — the argument box stays byte-for-byte what [`crate::approvals::consume`] compares.
/// Hits are joined in the order the box lists them, so the two rows read top-to-bottom alike,
/// and the row is one line because the card's height is arithmetic.
fn target_line(args: &serde_json::Value, naming: &Naming) -> String {
    let Some(map) = args.as_object() else { return String::new() };
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    keys
        .iter()
        .filter_map(|key| {
            let handle = map[*key].as_str()?;
            let name = naming.get(handle)?;
            let shown: String = handle.chars().take(TARGET_HANDLE_CHARS).collect();
            let head = if shown.chars().count() < handle.chars().count() {
                format!("{shown}\u{2026}")
            } else {
                shown
            };
            Some(format!("{key} {head} is \u{201c}{name}\u{201d}"))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Where a surface answers right now: its window's socket, or else its service's.
///
/// The window first, as every client resolves a name (docs/surface-protocol.md, "Resolving a
/// name"): it is what the person is looking at, and it is the one an act would reach. A socket
/// file nobody listens on is a closed window, not an answer.
pub(crate) fn surface_address(dir: &std::path::Path, surface: &str) -> Option<String> {
    surface_address_by(dir, surface, std::time::Instant::now() + std::time::Duration::from_millis(500))
}

/// [`surface_address`], each probe over by `deadline` (and by 500 ms each, whichever is first).
pub(crate) fn surface_address_by(dir: &std::path::Path, surface: &str, deadline: std::time::Instant) -> Option<String> {
    [format!("app-{surface}.sock"), format!("{surface}.sock")]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|path| {
            let by = deadline.min(std::time::Instant::now() + std::time::Duration::from_millis(500));
            path.to_str().is_some_and(|p| crate::ask_window_reading::connect_by(p, by).is_ok())
        })
        .map(|path| path.to_string_lossy().into_owned())
}

/// A Mind's own Terminal window, named as the Mind names it: `terminal#N`, N from 2 to 9999 with no
/// leading zero (the form `yos` and the window itself accept; 1 is the person's). Anything else with
/// a `#` is no window and no surface. #1742
pub(crate) fn window_instance(app: &str) -> Option<u32> {
    let key = app.trim().to_lowercase();
    let n = key.strip_prefix("terminal#")?;
    (!n.starts_with('0') && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()))
        .then(|| n.parse::<u32>().ok())
        .flatten()
        .filter(|n| (2..=9999).contains(n))
}

/// The card's note for a Mind's window. It says which window and that it is not the person's
/// Terminal; it claims no owner. #1742
pub(crate) fn window_note(n: u32) -> String {
    format!("This is for Mind Terminal window {n}, not your Terminal.")
}

/// What a card and a grant are bound to for `app`: `terminal#N` for a Mind's window, spelt one way,
/// and the surface the app answers on for anything else. The window spends as exactly this
/// (`yantrik_app::control::grant_app_for`).
fn bound_app(app: &str) -> Option<String> {
    match window_instance(app) {
        Some(n) => Some(format!("terminal#{n}")),
        None => surface_for(app),
    }
}

/// The app the command, taint and grading rules see: `terminal` for `terminal#N`, because a Mind's
/// window runs exactly what the person's Terminal runs. The card and a session rule keep `terminal#N`.
fn folded_for_rules(app: &str) -> &str {
    if app.starts_with("terminal#") { "terminal" } else { app }
}

/// The control surface an app name answers on.
///
/// The desktop's catalogue first: `shell` and `yantrik` are the desktop, a screen is part of
/// it, and every app that declares a surface in its `.desktop` file answers to its id, its
/// aliases and what it is called — "Downloads" is described as `download-manager`, an approval
/// asked for `container-manager` (the app's name everywhere but on its socket) is bound to
/// `containers`. Then a surface answering under its own name without being in the catalogue at
/// all, which is not a reason to pretend it does not exist: an app's window, or a service.
pub(crate) fn surface_for(app: &str) -> Option<String> {
    surface_in(
        app,
        &crate::apps::Catalogue::shared().get(),
        &yantrik_ipc_transport::server::socket_dir(),
    )
}

/// [`surface_for`], against a catalogue and a socket directory the caller names.
fn surface_in(
    app: &str,
    installed: &[crate::apps::DesktopEntry],
    dir: &std::path::Path,
) -> Option<String> {
    let key = app.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }
    crate::wire::dock::surface_for(&key, installed).or_else(|| {
        let folded = crate::apps::fold_name(&key);
        (crate::apps::is_surface_name(&folded) && surface_address(dir, &folded).is_some())
            .then_some(folded)
    })
}

/// The sentence the card owes the person when the declared grade is not the published one.
///
/// Both directions are said, because either way the card is about to show a grade the caller did
/// not name and a person comparing the two should not have to wonder. The understated direction
/// is the one that matters — it is how a `dangerous` action would have been asked about as
/// though it were routine — and it is why this is checked at all.
fn grade_note(claimed: &str, published: &str) -> String {
    let claimed = claimed.trim();
    if claimed.eq_ignore_ascii_case(published) {
        return String::new();
    }
    let note = format!("Caller said `{claimed}`; the app publishes `{published}`.");
    if note.chars().count() <= NOTE_CHARS {
        return note;
    }
    let head: String = note.chars().take(NOTE_CHARS).collect();
    format!("{head}\u{2026}")
}

// ── The claim, and the fact beside it ───────────────────────────────

/// What this machine can establish about whoever is on the socket right now.
///
/// **Called from inside an action handler and nowhere else.** The pid comes from a thread-local
/// that `yantrik-app-runtime::control` installs for the duration of one dispatch, so anywhere
/// else it is either empty or — worse — somebody else's request. It is also read *now* rather
/// than when the card is drawn: the direct peer of an MCP-borne request is `python3 yos`, which
/// runs one JSON-RPC call and exits, so a `/proc` walk a second later finds nothing.
///
/// `claimed` is only used to decide whether the two disagree. It never becomes part of the
/// verified answer; that is the entire point of the split.
pub(crate) fn who_is_asking(claimed: &str) -> approvals::Verified {
    let mut verified = who_is_calling(claimed);
    // Which of the person's agents it is for: from the token beside the arguments, checked against
    // the same kernel-verified caller, never from anything the request says (design decision 4).
    let calling = crate::control_agent_terminal::calling_agent();
    let caller = calling.as_ref().and_then(|who| who.as_ref().ok()).map(|agent| agent.to_string());
    let (agent, doubt) = agent_fact(calling);
    if verified.mind_by_pid {
        verified.attached_mind = background_name(&agent, &verified.attached_mind);
    }
    // The person's turn it answers, from the shell's own record: a no is kept for that turn and no other (`approvals::same_turn`).
    verified.turn = (!agent.is_empty()).then(|| crate::turn_now::persons_turn_number_for(&agent)).flatten();
    verified.agent = agent;
    // The grant is spent by the one that called, which is not the card's agent when the card is the chat's (`asked_as::spender`).
    // And by the very token it asked with: an Allow given to one request is not another's (#2112).
    if caller.is_some() {
        verified.asked_with = yantrik_app_runtime::control::agent_token().map(|t| yantrik_ipc_transport::reach::token_digest(&t)).unwrap_or_default();
    }
    verified.caller = crate::asked_as::spender(caller, &verified.agent);
    verified.discrepancies.extend(doubt);
    verified
}

/// A card for the harness's gateway agent (`hermes:gateway`, #411) names the mind with
/// "(background)": its work is a job, a task or another chat's, not the conversation the person is
/// in. The mind's name is the one the kernel's pid walk found; the harness id when it found none.
fn background_name(agent: &str, shown: &str) -> String {
    let id = crate::agents::AgentId(agent.to_string());
    if agent.is_empty() || id.conversation() != crate::agents::AgentId::GATEWAY {
        return shown.to_string();
    }
    let name = if shown.trim().is_empty() { id.harness() } else { shown.trim() };
    format!("{name} (background)")
}

/// The agent a call is for, as a card and a log may show it, and the sentence the card owes the
/// person when a token came and was not believed. Never the token: only the agent it names.
fn agent_fact(calling: Option<Result<crate::agents::AgentId, String>>) -> (String, Option<String>) {
    if let Some(Err(why)) = &calling {
        tracing::info!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "an agent token came with a request and was not believed");
    }
    // A card the shell raises for the turn an agent is answering (`control_web`) is that agent's: Hermes calls as its gateway.
    crate::asked_as::card_agent(calling.map(|c| c.map(|agent| agent.to_string())), crate::asked_as::current().as_deref())
}

/// Draw a request in the pane of the agent it is for, when it is for one. `agent` is the verified
/// agent — [`who_is_asking`]'s, from the token — and empty means no pane: a caller that runs as no
/// agent, or one whose token was not believed, is asked in the Lens alone. Returns whether a pane
/// got it.
fn draw_in_pane(agent: &str, request: &str, app: &str, action: &str) -> bool {
    if agent.is_empty() {
        return false;
    }
    crate::agents::store().approval_asked(&crate::agents::AgentId(agent.to_string()), request, &format!("{app}.{action}"));
    true
}

/// May the caller spend request `id`, which was asked for `asked_for` (empty: for no agent)?
///
/// The rule is `yantrik_ipc_transport::gate::grant_belongs`, shared with the tests that stand in
/// for this shell so they cannot be looser or stricter than it (#1348). In short: an agent spends
/// only what was asked for it, whichever door the spend came through (#182) — the socket's
/// `consume_approval` or the shell's own in-process dispatch; a token that was not believed
/// spends nothing; a child handed its parent's request id is refused, because a child starts
/// with no grants. A call that names no agent spends as no agent, as before — except for a strict
/// action (`always_asked::STRICT_ABOUT_AGENTS`, today `shell.send_mail`), where it cannot spend a
/// grant an agent asked for. The Python surfaces spend with no token until #466 (tracked in #1640).
fn grant_belongs(
    id: &str,
    asked_for: &str,
    calling: &Option<Result<crate::agents::AgentId, String>>,
    app: &str,
    action: &str,
) -> Result<(), String> {
    let seen = calling.as_ref().map(|who| who.as_ref().map(|agent| agent.0.as_str()).map_err(|why| why.as_str()));
    yantrik_ipc_transport::gate::grant_belongs(id, asked_for, seen, app, action)
}

/// May a call with `token` spend request `id`? One agent has more than one token when it was asked in
/// more than one way, and an Allow is for the request it was asked in: a pressed one's is not spent by
/// what was heard, nor the other way. A call with no token is [`grant_belongs`]'s to judge.
fn asked_with_this_token(id: &str, token: Option<&str>) -> Result<(), String> {
    match (approvals::asked_with(id), token) {
        (Some(asked), Some(token)) if !asked.is_empty() && asked != yantrik_ipc_transport::reach::token_digest(token) => Err(format!(
            "`{id}` was asked for in another request than the one this call is made for. An Allow is for the \
             request it was given in — ask for your own. Nothing was authorised."
        )),
        _ => Ok(()),
    }
}

/// Who the `consume_approval` call being dispatched is for (#182).
///
/// An app that spends a grant forwards the spend here: the token rides beside `args` as always,
/// and the pid the kernel stamped on the call the token arrived in rides among the arguments —
/// because the peer of a forwarded call is the app, and a token is checked against the process
/// tree it was issued into, never against whoever happens to hold the socket.
///
/// That pid is believed only when this call's own peer runs an executable named like one of the
/// desktop's binaries (`owner::is_own_binary`): a pid a call is judged by is never anything the
/// caller wrote (`identity`'s rule), and a direct caller holding a stolen token could otherwise
/// write a harness's pid and pass the process-tree check with it. Any other caller — python's
/// SDK spends, the person's own `yos act`, anything else on the socket — is judged by its own
/// kernel pid, as before. The check is a name, so same-user code can pass it (#154).
fn spending_agent(args: &serde_json::Value) -> Option<Result<crate::agents::AgentId, String>> {
    let forwarder = yantrik_app_runtime::control::caller()
        .and_then(|who| yantrik_ipc_transport::owner::exe_of(who.pid))
        .is_some_and(|exe| yantrik_ipc_transport::owner::is_own_binary(&exe));
    spending_agent_with(args, forwarder)
}

/// [`spending_agent`] with the forwarder question already answered. Split out because a test
/// binary is never a forwarder, so only this way can a test reach the branch that believes
/// `caller_pid` — the one every agent spend through a Rust app takes.
pub(crate) fn spending_agent_with(
    args: &serde_json::Value,
    forwarder: bool,
) -> Option<Result<crate::agents::AgentId, String>> {
    let forwarded = if forwarder {
        args.get("caller_pid").and_then(|v| v.as_u64()).map(|pid| pid as u32).filter(|pid| *pid > 0)
    } else {
        None
    };
    // A Mind's window forwards no pid: it is pid 0 to the shell inside its own pid namespace. Over
    // its own channel, while the shell is carrying that Mind's call to it, the shell vouches from
    // its own record of the carry (never from anything in this request).
    let vouched = || {
        let token = yantrik_app_runtime::control::agent_token()?;
        let peer = yantrik_app_runtime::control::caller().map(|c| c.pid);
        crate::terminal_windows::pid_for_spend(yantrik_app_runtime::control::over_channel(), peer, &token)
    };
    match forwarded.or_else(|| vouched()) {
        Some(pid) => crate::control_agent_terminal::calling_agent_at(Some(pid)),
        None => crate::control_agent_terminal::calling_agent(),
    }
}

/// How the shell's own dispatch spends a grant, in-process (#116): the same store and the same
/// checks the socket door applies — including whose grant it is (#182). The dispatch hands the
/// spender the agent the call arrived as, token and kernel's pid together, which is everything
/// `consume_approval` would otherwise read off the forwarded call itself.
fn spend_in_process(
    id: &str,
    app: &str,
    action: &str,
    args: &serde_json::Value,
    caller: Option<&yantrik_app_runtime::control::CallingAgent>,
) -> Result<(), String> {
    let calling = caller.map(|c| crate::control_agent_terminal::agent_for(&c.token, c.pid));
    grant_belongs(id, approvals::agent_of(id).as_deref().unwrap_or_default(), &calling, app, action)?;
    asked_with_this_token(id, caller.map(|c| c.token.as_str()))?;
    approvals::consume(id, app, action, args)
}

/// How request `id` came out, for the pane of the agent that asked: `None` while it is waiting.
fn settled_as(id: &str) -> Option<(crate::agents::ApprovalOutcome, String)> {
    use crate::agents::ApprovalOutcome as Pane;
    let (outcome, record) = approvals::outcome(id)?;
    let outcome = match outcome {
        approvals::Outcome::Allowed => Pane::Allowed,
        approvals::Outcome::Denied => Pane::Denied,
        approvals::Outcome::Unanswered => Pane::Expired,
        approvals::Outcome::Withdrawn => Pane::Withdrawn,
    };
    Some((outcome, record))
}

fn who_is_calling(claimed: &str) -> approvals::Verified {
    let Some(caller) = yantrik_app_runtime::control::caller() else {
        // No credentials at all: a TCP connection on the Windows dev build, or a peer that was
        // gone before `SO_PEERCRED` could be read. The card says "could not be identified"
        // rather than falling back to believing the name, which is what it did before.
        return approvals::Verified {
            line: "could not be identified".to_string(),
            ..Default::default()
        };
    };

    // A different uid is worth saying out loud rather than quietly resolving. The socket
    // directory is 0700 today, so this should be unreachable for anyone but root — which makes
    // it exactly the thing to notice if it ever happens.
    if caller.uid != own_uid() && !yantrik_ipc_transport::mind_door::is_mind(caller.uid) {
        tracing::warn!(
            pid = caller.pid,
            caller_id = caller.uid,
            "a request arrived on the control socket from another user"
        );
    }

    // One read of the harness registry, used twice: resolving reads it to match an ancestor
    // against an attached mind, and the mismatch check reads it to find the mind the claimed
    // name names. `Host::list` locks and reaps, and this runs on the UI thread.
    let minds = crate::caller_identity::attached_minds();
    let identity = crate::caller_identity::resolve_with(caller.pid, &minds);

    approvals::Verified {
        line: identity.line(),
        exe: identity.exe(),
        pid: identity.pid(),
        // What the card names: by pid, or by a word of the program's name that is the mind's own.
        attached_mind: identity.shown_mind.clone().unwrap_or_default(),
        mind_by_pid: identity.attached_by_pid,
        catalogue_identity: identity.pid_mind.as_ref().and_then(|mind| {
            let catalogue = crate::harness_catalogue::manifests();
            let entry = catalogue.get(&mind.id)?;
            Some((mind.id.clone(), entry.name.clone()))
        }),
        discrepancies: {
            let said = crate::caller_identity::mismatch(claimed, &identity, &minds);
            if said.is_empty() { Vec::new() } else { vec![said] }
        },
        agent: String::new(),
        // The rule `CallerIdentity::line` uses for its terminal prefix, kept as a fact.
        from_terminal: !identity.attached_by_pid && identity.via_shell,
        raised_by_desktop: false,
        turn: None,
        caller: String::new(),
        asked_with: String::new(),
    }
}

/// This process's own uid, for the comparison above. `libc` is not a dependency of this crate
/// and does not need to become one: the shell's own runtime directory is owned by it.
pub(crate) fn own_uid() -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        return std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    }
    #[cfg(not(unix))]
    {
        u32::MAX
    }
}

/// What `describe shell` publishes under `pending_approvals`.
///
/// Every argument is shown. That is deliberate and it is not a leak of anything a caller does
/// not already have: seeing a request tells you what was asked, and consuming it still needs a
/// grant that only a click creates. What it buys is worth more — a second mind, or a test, can
/// see that the machine is waiting on a person rather than hung.
///
/// `requester` and `verified` are two keys and not one, in the same order the card draws them.
/// A caller reading this has to be able to see that the first is a claim and the second is not.
pub fn pending_for_describe() -> serde_json::Value {
    serde_json::Value::Array(
        approvals::pending()
            .into_iter()
            .map(|card| {
                serde_json::json!({
                    "id": card.id,
                    "requester": card.requester,
                    "verified": card.verified.to_json(),
                    "app": card.app,
                    "action": card.action,
                    "grade": card.grade,
                    "age_secs": card.age_secs,
                })
            })
            .collect(),
    )
}

/// What `describe shell` publishes under `mind_mode`.
///
/// The bridge reads this on the same `describe shell` it already reads the ceiling from, and
/// makes the run/ask/refuse decision itself — one read per `os_act` rather than a second round
/// trip to ask the shell to decide. That means the table lives in two places, which is a real
/// cost and is written down in `design/mind-modes-2026-09-21.md`; the Rust one in
/// `mind_mode::Modes::decide` is the definition and the one with the tests.
pub fn mind_mode_for_describe() -> serde_json::Value {
    crate::mind_mode::snapshot()
}

/// The last few things that ran without anybody being asked. See `mind_mode`'s audit section.
pub fn mind_audit_for_describe() -> serde_json::Value {
    crate::mind_mode::recent_for_describe()
}

/// The machine's standing ceiling for callers on the socket, published so the bridge can read it.
///
/// The same value `yantrik-app-runtime::control` enforces, read from the same file by the same
/// function — not `ui.get_settings_tool_permission()`, which is the Settings screen's copy and
/// would be one save behind on a machine where somebody had just tightened it. Publishing the
/// enforced value means a bridge that reads this and a bridge that provokes a `CEILING:` refusal
/// get the same answer.
///
/// It is a file read on the UI thread, which is a thing to be careful about; it is a few hundred
/// bytes, and `describe` already reads the pin list and the app catalogue from disk beside it.
pub fn machine_ceiling() -> String {
    yantrik_app_runtime::control::configured_ceiling()
}

// ── What only a person may do ───────────────────────────────────────

/// Wire the Allow and Deny buttons, and the tick that lets an expiry reach the screen.
///
/// This is the whole of the granting path. Two callbacks, each one line, each reachable only
/// from a `TouchArea` in `intent_lens.slint`. Nothing else in this crate calls
/// `approvals::grant` or `approvals::deny`, and they are `pub(crate)` so nothing outside it can.
pub fn wire(ui: &App, bridge: std::sync::Arc<crate::bridge::CompanionBridge>) {
    // The apps spend a grant through this shell's `consume_approval` over the socket. This
    // shell's own dispatch cannot — asking itself over its own socket from its own RPC thread is
    // a call that cannot be answered until it returns — so it spends them in-process, through
    // the same store and the same checks, the agent the spend arrived as among them (#182).
    // Still not a way to grant: `consume` burns what a click created and refuses everything else.
    yantrik_app_runtime::control::spend_grants_with(spend_in_process);

    crate::card_watch::attach(ui.as_weak());
    crate::wire::app_act::attach(ui);

    let allow_ui = ui.as_weak();
    ui.on_approval_allow(move |id| {
        let id = id.to_string();
        // A press this soon after the shell came forward over another window may be a click
        // meant for that window landing on Allow (card_watch). The card stays up to be answered.
        if crate::card_watch::just_raised() {
            tracing::info!(request_id = %id, "ignored Allow pressed right after the shell came forward");
            return;
        }
        match approvals::grant(&id) {
            Ok(()) => tracing::info!(request_id = %id, "a person allowed one action, once"),
            // Not fatal and not silent: the usual cause is a double click, or a card that
            // expired between the paint and the press.
            Err(e) => tracing::info!(request_id = %id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "Allow did not apply"),
        }
        if let Some(ui) = allow_ui.upgrade() {
            sync(&ui);
        }
    });

    // "Allow for this session" — one click that does two things, in this order.
    //
    // The grant first: the caller waiting on the socket needs it. Then the rule, which stops the same
    // question coming back; if it is refused (the grade or purpose changed between paint and press)
    // the person still got the action they pressed for, and the refusal is logged. On a tainted
    // command's card in plain Bypass the press also answers for the conversation (#1521).
    let session_ui = ui.as_weak();
    ui.on_approval_allow_session(move |id| {
        let id = id.to_string();
        if crate::card_watch::just_raised() {
            tracing::info!(request_id = %id, "ignored Allow for this session pressed right after the shell came forward");
            return;
        }
        let card = approvals::card(&id);
        // Press and paint are not one moment: a card with no standing yes (explained, #137) gets one action, no rule.
        if card.as_ref().is_some_and(|card| !card.can_session) {
            match approvals::grant(&id) {
                Ok(()) => tracing::info!(request_id = %id, "allowed once: this card offers no session rule"),
                Err(e) => tracing::info!(request_id = %id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "Allow did not apply"),
            }
            if let Some(ui) = session_ui.upgrade() {
                sync(&ui);
            }
            return;
        }
        // On a conversation card the press is that answer ONLY, no session rule (#1522, B): a session rule is one agent's, and this answer is for the conversation, not for an (app, action) pair of one agent.
        let conversation = match approvals::grant_for_session(&id) {
            Ok(()) => {
                tracing::info!(request_id = %id, "a person allowed one action for this session");
                crate::conversation_allow::answered(&id)
            }
            Err(e) => {
                tracing::info!(request_id = %id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "Allow for this session did not apply");
                if let Some(ui) = session_ui.upgrade() {
                    sync(&ui);
                }
                return;
            }
        };
        // Never for one of the four questions (#1313, M1): a rule would answer every later plan unasked.
        if let Some(card) = card.filter(|c| !conversation && !crate::approval_whole::is_question(&c.app, &c.action)) {
            if let Err(e) =
                // `said`, not `purpose`: the app's own sentence, whole, which the caller cannot
                // leave out and the card's bound cannot cut (#504).
                crate::mind_mode::person_add_rule(&card.verified.agent, &card.app, &card.action, &card.grade, &card.said)
            {
                tracing::warn!(request_id = %id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "no session rule was made for it");
            }
        }
        if let Some(ui) = session_ui.upgrade() {
            sync(&ui);
            publish_mode(&ui);
        }
    });

    let deny_ui = ui.as_weak();
    ui.on_approval_deny(move |id| {
        let id = id.to_string();
        match approvals::deny(&id) {
            Ok(()) => tracing::info!(request_id = %id, "a person denied one action"),
            Err(e) => tracing::info!(request_id = %id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "Deny did not apply"),
        }
        if let Some(ui) = deny_ui.upgrade() {
            sync(&ui);
        }
    });

    // ── The mode, and the two things only a person may do to it ──
    //
    // These three callbacks are the ONLY callers of `mind_mode::person_*`, and they are
    // callbacks — a `TouchArea` in `mind_mode_menu.slint`, reached by a pointer. Nothing on the
    // control surface can reach them; `mind_mode_only_a_person_can_raise_the_mode` below reads
    // the source of every `control*.rs` to keep it that way.
    let chosen_ui = ui.as_weak();
    ui.on_mind_mode_chosen(move |mode| {
        let Some(mode) = crate::mind_mode::Mode::parse(&mode) else { return };
        // Either bypass has its own callback because it has its own confirmation and its own
        // duration. Letting one arrive here would mean one click could enter it, and a bypass
        // is the one kind of mode that must cost a deliberate second answer.
        if mode.is_bypass() {
            tracing::warn!(mode = mode.as_str(), "a bypass does not arrive through the plain mode chooser");
            return;
        }
        crate::mind_mode::person_set_mode(mode, crate::mind_mode::Bypass::Hour);
        tracing::info!(mode = mode.as_str(), "a person set the mind mode");
        if let Some(ui) = chosen_ui.upgrade() {
            publish_mode(&ui);
        }
    });

    // How long, off the red confirmation: Bypass (`bypass_all`) asks nothing (#1687). Anything else —
    // a mode that is not Bypass, a duration that is not one of the three — is dropped, never read
    // as a default.
    let bypass_ui = ui.as_weak();
    ui.on_mind_bypass_chosen(move |kind, duration| {
        let Some(mode) = crate::mind_mode::Mode::parse(&kind).filter(|m| m.is_bypass()) else { return };
        let Some(bypass) = crate::mind_mode::Bypass::parse(&duration) else { return };
        crate::mind_mode::person_set_mode(mode, bypass);
        tracing::warn!(mode = mode.as_str(), duration_kind = %duration, "a person put this desktop into a bypass");
        if let Some(ui) = bypass_ui.upgrade() {
            publish_mode(&ui);
        }
    });

    // The bar's one-press Stop (#1687): ends Bypass now, back to the mode it came from, which clears
    // the session rules as the clock running out does.
    let stop_ui = ui.as_weak();
    ui.on_mind_bypass_stop(move || {
        if crate::mind_mode::person_stop_bypass() {
            tracing::warn!("a person stopped Bypass");
        }
        if let Some(ui) = stop_ui.upgrade() {
            publish_mode(&ui);
        }
    });

    let revoke_ui = ui.as_weak();
    ui.on_mind_rule_revoked(move |app, action| {
        crate::mind_mode::person_revoke_rule(&app, &action);
        tracing::info!(app = %app, action = %action, "a person revoked a session rule");
        if let Some(ui) = revoke_ui.upgrade() {
            publish_mode(&ui);
        }
    });

    // Private mode (Pranab, 28 September 2026): the Mind off and nothing recorded, until the
    // person turns it off. A pointer's choice like the modes, from the menu or the Lens's offer to
    // leave it: nothing on the socket reaches it. The file is written first; if it cannot be, the
    // switch shows where it really is rather than where it was pressed.
    let private_ui = ui.as_weak();
    ui.on_mind_private_chosen(move |on| {
        match crate::private_mode::person_set_private(on) {
            Ok(()) => {
                crate::private_mode::enforce(on, &bridge);
                tracing::warn!(state = on, "a person turned Private mode");
            }
            Err(e) => {
                tracing::error!(state = on, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "Private mode could not be written; it did not change");
                crate::wire::notifications::private_mode_notice(
                    if on { "Private mode did not turn on" } else { "Private mode did not turn off" },
                    &format!("Its file could not be written: {e}"),
                );
            }
        }
        if let Some(ui) = private_ui.upgrade() {
            ui.set_private_mode(crate::private_mode::is_on());
            // The gateway refuses accounts off this machine while private: the composer's line
            // for a mind on it says so, and says where words go again once it is off.
            crate::wire::runs_on_card::publish(&ui);
        }
    });

    // Where a mind's apps open (#239). A pointer's choice, wired here beside the modes for the
    // same reason they are: nothing on the socket reaches it.
    let mind_view_ui = ui.as_weak();
    ui.on_mind_view_chosen(move |on| {
        if let Err(e) = crate::wire::settings::set_minds_open_in_mind_view(on) {
            tracing::warn!(error = %e, state = on, "where minds open apps was not saved");
        }
        tracing::info!(state = on, "a person chose where a mind's apps open");
        if let Some(ui) = mind_view_ui.upgrade() {
            ui.set_mind_view_on(crate::wire::settings::minds_open_in_mind_view());
        }
    });
    ui.set_mind_view_on(crate::wire::settings::minds_open_in_mind_view());

    publish_mode(ui);

    let tick_ui = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, REFRESH, move || {
        crate::timer_census::tick(concat!(file!(), ":", line!()));
        if let Some(ui) = tick_ui.upgrade() {
            sync_if_changed(&ui);
            // The countdown on the chip has to move every second while a bypass is running, and
            // a lapsed one has to stop saying "Bypass" — which nothing pushes, because an expiry
            // is a fact about the clock. Republished only when the label actually changes, so a
            // machine in `ask` mode rebuilds nothing on any of these ticks.
            crate::mind_mode::lapse();
            // And say so. The chip changing is not telling anybody: the person this matters
            // most to is the one who chose "1 hour" and left the room, and the chip is the only
            // thing that moved while they were gone. No second timer — the lapse is noticed on
            // the tick that was already looking, and `take_lapse_notice` answers once, so the
            // fifty-nine ticks after it in that minute say nothing.
            if let Some(ended) = crate::mind_mode::take_lapse_notice() {
                tracing::info!(
                    back_to_kind = ended.back_to.as_str(),
                    unasked_count = ended.unasked,
                    "a bypass ran out on its own"
                );
                crate::wire::notifications::bypass_ended(ended);
            }
            publish_mode_if_changed(&ui);
        }
    });
    // The same keep-alive every timer in `wire::timers` uses: a dropped `Timer` stops.
    std::mem::forget(timer);
}

// ── Cards onto the screen ───────────────────────────────────────────

thread_local! {
    /// What the screen is showing, so a tick that changes nothing repaints nothing.
    static SHOWN: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The age of a card as the screen draws it (`age_text` in `row_for`): empty once decided.
fn age_shown(card: &Card) -> String {
    if card.status == Status::Pending {
        approval_wording::expires_text(approvals::REQUEST_TTL.as_secs().saturating_sub(card.age_secs))
    } else {
        String::new()
    }
}

fn fingerprint(cards: &[Card], pane: &str) -> String {
    let cards = cards
        .iter()
        .map(|c| {
            // What the card draws of its age is the expiry line, which moves once a minute — so
            // that, never the seconds: a waiting card must not be republished (and its window
            // repainted) every second for a number nothing draws (#1664).
            format!("{}:{}:{}", c.id, c.status.as_str(), age_shown(c))
        })
        .collect::<Vec<_>>()
        .join("|");
    // The pane is part of what is shown: walking to the Agents screen, or to another agent
    // there, moves a waiting card between the popup and the pane (#212).
    format!("{cards}|pane:{pane}")
}

/// The agent whose pane is on screen right now, or "" when no pane is: the Agents screen with a
/// run opened. That pane is where the agent's own card is answered,
/// so the popup must not draw it a second time (#212).
fn pane_agent(ui: &App) -> String {
    let g = ui.global::<crate::AgentsState>();
    pane_agent_of(ui.get_current_screen() == crate::wire::agents::SCREEN, g.get_detail_open(), &g.get_selected())
}

/// [`pane_agent`] without the window, so every case is a test. A run opened over the workroom is
/// the pane; the workroom's own pages are not, and a request on its shelf is answered in the popup
/// until its run is opened. `selected` is the screen's key, `agent#n` for a run of a chat: the
/// card is the agent's. A key that names nothing is no pane, so the popup keeps the card (a card
/// hidden from the popup and not drawn in a pane is a decision nobody can make).
fn pane_agent_of(on_agents_screen: bool, detail_open: bool, selected: &str) -> String {
    if !on_agents_screen || !detail_open || selected.is_empty() {
        return String::new();
    }
    crate::agents::RowKey::parse(selected).agent.0
}

/// Whether a card is answered in the pane on screen. The pane draws live buttons for exactly
/// the pending cards of the agent it shows (`approval_of` in wire/agents.rs), so this is the
/// same predicate: the verified agent, never anything the request says. A card with no agent
/// — a caller that is no agent, or a token that was not believed — is in no pane and stays on
/// screen.
fn in_the_pane(card: &Card, pane: &str) -> bool {
    !pane.is_empty() && card.verified.agent == pane
}

/// What the screen draws: every decided record, and the oldest pending card that is not being
/// answered in the pane on screen. `cards()` returns the records first and then the pending in
/// order, so the first pending row kept here is the oldest — one card at a time, as before.
fn cards_for_screen<'a>(cards: &'a [Card], pane: &str) -> Vec<&'a Card> {
    let mut out: Vec<&Card> = Vec::new();
    let mut front = false;
    for card in cards {
        if card.status != Status::Pending {
            out.push(card);
        } else if !front && !in_the_pane(card, pane) {
            front = true;
            out.push(card);
        }
    }
    out
}

/// The pane to leave the card to, asked only while something is waiting: with nothing pending
/// there is no card to place, and moving about the desktop must not repaint the records.
fn pane_now(ui: &App, cards: &[Card]) -> String {
    if cards.iter().any(|c| c.status == Status::Pending) {
        pane_agent(ui)
    } else {
        String::new()
    }
}

/// The agent whose conversation the Lens is: the active mind's `<harness>:main`, or "" when no
/// harness host is up (the built-in companion holds no agents, so no card is its).
fn lens_agent() -> String {
    crate::wire::harness::host().map(|h| crate::agents::feed::main_agent(&h.active_id()).0).unwrap_or_default()
}

/// Whether the Lens hosts a card: only a request its own mind raised, matched on the verified
/// agent — the token the shell checked, never the request's words — exactly as an agent's pane
/// matches its own (`in_the_pane`). Everything else is the shell's top-right card's (sign-off
/// item 6): a terminal program's request drawn inside a mind's conversation reads as that mind
/// asking.
fn in_the_lens(card: &Card, lens: &str) -> bool {
    !lens.is_empty() && card.verified.agent == lens
}

/// What the Lens draws of what the screen draws: its own mind's records and card, nothing else.
fn cards_for_lens<'a>(on_screen: &[&'a Card], lens: &str) -> Vec<&'a Card> {
    on_screen.iter().copied().filter(|c| in_the_lens(c, lens)).collect()
}

fn lens_fingerprint(cards: &[Card], pane: &str, lens: &str) -> String {
    let turn = crate::turn_now::turn_snapshot(lens).map(|t| t.0);
    format!("{}|lens:{lens}|turn:{turn:?}", fingerprint(cards, pane))
}

fn sync_if_changed(ui: &App) {
    let cards = approvals::cards();
    let pane = pane_now(ui, &cards);
    let lens = lens_agent();
    // The Lens's mind is part of what is shown: switching minds moves a card between the Lens
    // and the top-right corner.
    let now = lens_fingerprint(&cards, &pane, &lens);
    let changed = SHOWN.with(|shown| {
        if *shown.borrow() == now {
            false
        } else {
            *shown.borrow_mut() = now;
            true
        }
    });
    if changed {
        publish(ui, cards, &pane, &lens);
    }
}

thread_local! {
    static CHAT_START: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Called only once the Lens has accepted the new chat, after its busy check.
pub(crate) fn new_chat(ui: &App) {
    CHAT_START.set(Some(std::time::Instant::now()));
    sync(ui);
}

fn sync(ui: &App) {
    let cards = approvals::cards();
    let pane = pane_now(ui, &cards);
    let lens = lens_agent();
    SHOWN.with(|shown| *shown.borrow_mut() = lens_fingerprint(&cards, &pane, &lens));
    publish(ui, cards, &pane, &lens);
}

pub(crate) fn row_for(card: Card) -> crate::ApprovalRequest {
    // Only the app's Published description may supply the action label, never the caller.
    let published = approval_wording::Published::of(&card);
    let destructive = approval_wording::destructive(&card.grade, &card.said);
    let confirm = approval_wording::confirm_label(destructive, &card.action, published);
    // A command is drawn in its own box, always in view; the pinned line carries the rest (#1357).
    let cmd_at = card.open_ended.then(|| crate::approval_bounds::command_row(&card.args)).flatten();
    let others: Vec<String> = card.args.iter().enumerate().filter(|(i, _)| Some(*i) != cmd_at).map(|(_, a)| a.clone()).collect();
    // Only our own one-use retry has no caller claim. Keep the full binding in Details,
    // while the pinned line describes what that particular grant will do.
    let retry = card.verified.raised_by_desktop && card.app == "shell" && card.action == "retry_agent";
    let mut changes = approval_wording::consequences_for(crate::approval_whole::is_question(&card.app, &card.action), &card.action, published, &card.said, &card.target, &others);
    if retry {
        changes.what = "Sends the saved message to Pi once.".into();
        changes.exactly.clear();
    }
    let warning = approval_wording::warning_beside(&card.warning, &changes.undo);
    // A request that brought words of its own (`approvals::Wording`) has them drawn; the rest of
    // the card, and everything the caller says, is exactly what it was.
    let who = approval_wording::identity_for(&card.verified, &card.wording.asker);
    // Only a machine-confirmed process can wear the agent logo (#1745).
    let caller_confirmed = who.tag.is_empty() && card.wording.asker.is_empty() && !card.verified.raised_by_desktop && card.verified.pid > 0;
    let confirm = if card.wording.confirm.is_empty() { confirm } else { approval_wording::visible(&card.wording.confirm) };
    // Escape control, bidi and format characters before applying the checked row bounds (#639).
    let open_ended = card.open_ended;
    let draw = |a: &String| -> slint::SharedString { crate::approval_bounds::clip_row_for(open_ended, &if crate::approval_whole::is_question(&card.app, &card.action) { approval_wording::visible_row(a) } else { approval_wording::visible_row_raw(a) }).into() };
    let args: Vec<slint::SharedString> = others.iter().map(draw).collect();
    let command = cmd_at.map(|i| draw(&card.args[i])).unwrap_or_default();
    let target = approval_wording::visible(&card.target);
    let display = crate::approval_display::for_card(&card, caller_confirmed, destructive, &changes.exactly);
    // The line about a page stands once: where the question says it, on a line of its own, it is not said again as what the app says about
    // this call. That line only: the question can hold the caller's own words, and those never take a sentence of the app away.
    let explained = approval_wording::visible_sentence(&card.explained);
    let said = explained == yantrik_shell_core::show_file::PAGE_CARD_LINE && display.context.lines().any(|line| line == explained);
    let explained = if said { String::new() } else { explained };
    // Worked out before `card`'s fields are moved into the row.
    let age_text = age_shown(&card);
    crate::ApprovalRequest {
        // What the machine established, first, and the name the caller gave itself, under it
        // and marked unverified: the order the Notifications card already reads its sender in.
        identity: who.fact.into(),
        identity_tag: who.tag.into(),
        caller_confirmed,
        claim: if retry { Default::default() } else { approval_wording::claim(&card.requester).into() },
        confirm_label: if display.web { approval_wording::ALLOW_ONCE.into() } else { confirm.into() },
        decline_label: approval_wording::visible(&card.wording.decline).into(),
        destructive: destructive && !display.web,
        what: if display.compact || display.web { Default::default() } else { changes.what.into() },
        exactly: changes.exactly.into(),
        undo: if display.web { Default::default() } else { changes.undo.into() },
        id: card.id.clone().into(),
        // Which of the person's agents asked — from its token, never its words — so the card
        // names it wherever it is drawn (design decision 4). Empty for a caller that is no agent.
        agent: card.verified.agent.clone().into(),
        // Filled by whoever draws it, from the agents' store: `publish` for the Lens, the pane
        // from the agent it draws. Never from anything the request says.
        on_behalf: slint::SharedString::new(),
        requester: card.requester.into(),
        // Never blank. An empty line where the verified fact should be reads as "nothing to
        // report", which is the opposite of what an unidentifiable caller means — and the card
        // would silently lose a row, which is the height defect this design already had once.
        verified: if card.verified.line.is_empty() {
            "could not be identified".into()
        } else {
            card.verified.line.into()
        },
        // Escape even the caller's own grade string in a discrepancy (#639).
        discrepancies: ModelRc::new(VecModel::from(
            card.verified
                .discrepancies
                .iter()
                .map(|d| slint::SharedString::from(approval_wording::visible(d)))
                .collect::<Vec<_>>(),
        )),
        // Only name a window the grant actually binds. A service need not have one.
        window_label: match window_instance(&card.app) {
            Some(n) => format!("Mind Terminal window #{n}"),
            None if card.app == "terminal" => "Your Terminal window".into(),
            None if card.app == "shell" => "Desktop shell".into(),
            None => String::new(),
        }.into(),
        app: card.app.into(),
        action: card.action.into(),
        grade: card.grade.into(),
        // An action with nothing published about it is the case commit d73760d was about.
        // Say so rather than leaving a blank line where the reason should be.
        purpose: if card.purpose.is_empty() {
            "(the app publishes no description for this action)".into()
        } else {
            card.purpose.into()
        },
        // The caller's words, apart from the app's and labelled as the caller's (#504).
        caller_says: card.caller_says.into(),
        // The published first sentence leads. Details holds the full description.
        summary: approval_wording::visible(&card.summary).into(),
        question: display.title.into(),
        question_context: display.context.into(),
        compact_source: display.compact,
        show_source: !display.compact,
        action_label: display.action.into(),
        earlier_count: 0,
        args: ModelRc::new(VecModel::from(args)),
        target: target.into(),
        // The app's optional description of this call, bounded by the store.
        explained: explained.into(),
        // Less what the undo row already says (approval_wording::warning_beside).
        warning: warning.into(),
        can_session: card.can_session,
        session_covers: approvals::session_covers(&card.verified.agent).into(),
        conversation: crate::conversation_allow::offered(&card.id),
        open_ended,
        command,
        decision: match card.status {
            Status::Pending => "",
            Status::Granted | Status::Consumed => "allowed",
            Status::Denied => "denied",
            Status::Expired => "expired",
        }
        .into(),
        record: card.record.into(),
        decided_at: card.decided_at.into(),
        session: card.session,
        // Whole minutes and what happens then, so nothing on the card ticks (sign-off item 5).
        age_text: if card.status == Status::Pending {
            age_text.into()
        } else {
            slint::SharedString::new()
        },
    }
}

fn publish(ui: &App, cards: Vec<Card>, pane: &str, lens: &str) {
    let waiting = cards.iter().filter(|c| c.status == Status::Pending).count();
    // While anything waits, a window that takes focus over the shell is answered by bringing the
    // shell back (card_watch): a card behind Mind View is a decision nobody can make.
    crate::card_watch::set_waiting(
        cards.iter().filter(|c| c.status == Status::Pending).map(|c| c.id.as_str()),
    );
    // And which card a press would land on: the one in front, the one the pane on screen draws,
    // and that pane. The next card drawn where the last was answered starts the press guard
    // again, which a new id alone missed (final review of the card fix).
    let front = cards_for_screen(&cards, pane).into_iter().find(|c| c.status == Status::Pending);
    let in_pane = cards.iter().find(|c| c.status == Status::Pending && in_the_pane(c, pane));
    crate::card_watch::card_on_screen(
        front.map(|c| c.id.as_str()),
        in_pane.map(|c| c.id.as_str()),
        pane,
    );
    // Every waiting card, wherever it is drawn: the taskbar's count. `pending_approvals` below
    // holds only the one card on screen.
    ui.set_cards_pending(waiting as i32);
    // The desk's one line reads the same pending cards: an approval waiting is never "Nothing needs you".
    if crate::attention::feed_approvals(&cards) {
        crate::wire::for_you::repaint_line(ui);
    }
    crate::attention::publish(ui);

    // The same answers, in the pane of the agent each request was for: one request id, so
    // answering in either place settles both, and an expiry or a withdrawal reaches the pane on
    // the same turn it reaches the Lens.
    crate::agents::settle_approvals(settled_as);

    // One card at a time, even though up to three requests can be waiting — and never the one
    // the pane on screen is answering: that card the person reads beside the session it belongs
    // to, with the same buttons, and seeing it twice is seeing it nowhere (#212). The card was
    // drawn in one place or the other, never neither: the pane shows buttons for exactly the
    // cards `cards_for_screen` leaves out.
    //
    // Three cards stacked is 780px on an 800px screen: the third one's buttons land under the
    // taskbar, unreachable. It is also the wrong thing to show — a person facing a stack reads
    // none of them properly, which is the approval-fatigue failure the whole design is trying to
    // avoid. So the oldest is the one on screen and the rest wait behind a count.
    let mut shown: Vec<crate::ApprovalRequest> = Vec::new();
    let mut in_front: Vec<crate::ApprovalRequest> = Vec::new();
    let on_screen = cards_for_screen(&cards, pane);
    let in_lens = cards_for_lens(&on_screen, lens);
    for card in on_screen {
        let pending = card.status == Status::Pending;
        let lens_hosts = in_lens.iter().any(|c| c.id == card.id);
        let mut row = row_for(card.clone());
        // Who the agent works for — "Council recipe → Reviewer" — from how the shell started it.
        // Read here, where no other lock is held, never inside `row_for`, which the Agents pane
        // calls while it holds the agents' store.
        if !row.agent.is_empty() {
            let agent = crate::agents::AgentId(row.agent.to_string());
            row.on_behalf = crate::agents::store().read(|s| s.agent(&agent).map(|a| a.meta.on_behalf())).unwrap_or_default().into();
        }
        if pending {
            in_front.push(row.clone());
        }
        if lens_hosts {
            shown.push(row);
        }
    }

    // Two models from one list. The Lens draws its own mind's part of the conversation — the
    // records of what was decided as well as the card waiting, when its mind asked — and the
    // overlay over the other screens draws only the card, because a record is a thing to read
    // later, not a thing to put in front of somebody who is doing something else.
    //
    // Whether the card in front is the Lens's own: only then does an open Lens stand in for the
    // top-right card. A card the Lens does not host stays in the corner, over the Lens.
    ui.set_approval_in_lens(front.is_some_and(|c| in_the_lens(c, lens)));
    // Written into the models already on screen, row by row, whenever the same requests are
    // there: this runs every second while a card waits, and a new model makes Slint rebuild the
    // card — which dropped how far the person had scrolled, whether they had read to the end
    // (what Allow waits for when the card has to scroll), and Details and "show more" (fourth
    // review of #639). A new model only when the requests themselves change.
    if let Some(model) = crate::models::update(ui.get_pending_approvals(), in_front, |r| r.id.clone()) {
        ui.set_pending_approvals(model);
    }
    let start = crate::turn_now::turn_snapshot(lens).map(|t| t.1);
    crate::approval_display::group_earlier(&mut shown, start, CHAT_START.get(), approvals::decided_at);
    if let Some(model) = crate::models::update(ui.get_approvals(), shown, |r| r.id.clone()) {
        ui.set_approvals(model);
    }
    ui.set_approvals_waiting(waiting.saturating_sub(1) as i32);

    // Nothing is waiting any more — by a decision, or because it expired unanswered. Either way
    // the shell was pushed in front of whatever the person was using and now owes it back.
    if waiting == 0 {
        crate::card_front::give_the_screen_back();
    }
}

// ── The mode onto the screen ────────────────────────────────────────

thread_local! {
    /// What the chip and the menu are showing, so a tick that changes nothing repaints nothing.
    static MODE_SHOWN: RefCell<String> = const { RefCell::new(String::new()) };
}

fn mode_fingerprint() -> String {
    // Three cheap reads, deliberately not `snapshot()`: that one reads the machine ceiling off
    // disk, and this is asked once a second whether or not the menu is open.
    //
    // The chip label carries the countdown, so a bypass rebuilds once a second and nothing else
    // ever does. The audit's length is enough: entries are append-only.
    format!(
        "{}|{}|{}",
        crate::mind_mode::chip_label(),
        crate::mind_mode::rules_summary(),
        crate::mind_mode::recent(crate::mind_mode::AUDIT_PUBLISHED).len(),
    )
}

fn publish_mode_if_changed(ui: &App) {
    let now = mode_fingerprint();
    let changed = MODE_SHOWN.with(|shown| {
        if *shown.borrow() == now {
            false
        } else {
            *shown.borrow_mut() = now;
            true
        }
    });
    if changed {
        publish_mode(ui);
    }
}

/// One audit record as the mode menu draws it.
///
/// Pure and separate from the write so "the row names the actor" is a test that needs no shell
/// (#220). The menu row used to show only the time, the action, its arguments and the outcome,
/// so a list of unattended actions named everything except who did them. It now shows the
/// verified mind, or the caller's claim marked as a claim — see [`audit_actor`].
fn audit_row(e: &crate::mind_mode::AuditEntry) -> crate::MindAuditEntry {
    crate::MindAuditEntry {
        at: e.at.clone().into(),
        what: format!("{}.{}", e.app, e.action).into(),
        actor: audit_actor(e).into(),
        // One line, already bounded the way the card bounds them. Joined with two spaces rather
        // than newlines because this is a single elided `Text` in a menu, not a card. The grade
        // and the mode it ran under stay in `describe shell` and in the file; see the struct.
        args: e.args.join("  ").into(),
        outcome: e.outcome.clone().into(),
    }
}

/// Who did it, as this machine knows it: the verified mind or agent when there is one, and the
/// caller's own claim only marked as a claim — `requester` is self-declared text that any mind
/// can set to any name, including another mind's, and this row is what a person judges the
/// unattended runs by. The same pairing as everywhere else a claimed name is shown ("says the
/// caller": `intent_lens.slint`, the notifications after #134, `caller_identity.rs` / #43).
fn audit_actor(e: &crate::mind_mode::AuditEntry) -> String {
    let v = &e.verified;
    if !v.attached_mind.is_empty() && v.mind_by_pid {
        return v.attached_mind.clone();
    }
    // Matched only by a word of the program's own name: a match, not the mind (security review
    // of #648, M2).
    if !v.attached_mind.is_empty() {
        return format!("name matches {} (not verified)", v.attached_mind);
    }
    if !v.agent.is_empty() {
        return yantrik_ipc_transport::identity::Identity::agent(&v.agent).render();
    }
    if e.requester.is_empty() {
        return String::new();
    }
    format!("\u{201c}{}\u{201d} says the caller", e.requester)
}

fn publish_mode(ui: &App) {
    MODE_SHOWN.with(|shown| *shown.borrow_mut() = mode_fingerprint());
    // And to the apps, which enforce it (issue #116). Every change of mode or rule comes
    // through here, so this is the one place the file has to be kept true; it rewrites
    // nothing when nothing it says has changed.
    crate::mind_mode::publish_policy_file();

    let mode = crate::mind_mode::current();
    ui.set_mind_mode(mode.as_str().into());
    ui.set_mind_mode_label(crate::mind_mode::chip_label().into());
    // With the administrator's standing rules in it, so Settings does not promise a card before
    // commands on a machine that allows them from the start.
    ui.set_mind_mode_means(crate::mind_mode::meaning_now().into());
    ui.set_mind_ceiling(machine_ceiling().into());

    let snapshot = crate::mind_mode::snapshot();
    let row = |r: &serde_json::Value, by: &str| {
        let app = r["app"].as_str().unwrap_or_default().to_string();
        let action = r["action"].as_str().unwrap_or_default().to_string();
        // A session rule is one agent's: its row names whose, as `shell.agent_run · Pi (pi:c-151ffa)`.
        let agent = r["agent"].as_str().filter(|a| !a.is_empty()).map(|a| format!(" \u{b7} {}", crate::approvals::agent_label(a))).unwrap_or_default();
        crate::MindRule { label: format!("{app}.{action}{agent}{by}").into(), app: app.into(), action: action.into() }
    };
    let mut rules: Vec<crate::MindRule> = snapshot["session_rules"]
        .as_array()
        .map(|list| list.iter().map(|r| row(r, "")).collect())
        .unwrap_or_default();
    // The administrator's standing rules that are answering right now, in the same list and with
    // the same ✕ — which suspends one until the shell restarts (`Modes::person_revoke_rule`). The
    // row says whose rule it is, because the person did not press anything to make it.
    rules.extend(
        snapshot["standing_rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["in_force"] == true)
            .map(|r| row(r, " · this machine's administrator")),
    );
    ui.set_mind_session_rules(ModelRc::new(VecModel::from(rules)));
    ui.set_mind_rules_cleared(crate::mind_mode::cleared_note().into());

    // Newest first on screen. The list answers "what has it just done", and a person scanning it
    // reads from the top — which is the opposite of the transcript order the approval records
    // use, where the newest belongs nearest the thing waiting on you.
    let mut audit: Vec<crate::MindAuditEntry> = crate::mind_mode::recent(
        crate::mind_mode::AUDIT_PUBLISHED,
    )
    .iter()
    .map(audit_row)
    .collect();
    audit.reverse();
    ui.set_mind_audit(ModelRc::new(VecModel::from(audit)));
}

// ── Arguments as they actually arrive ───────────────────────────────

fn required(args: &serde_json::Value, key: &str) -> Result<String, String> {
    let value = text(args.get(key));
    if value.is_empty() {
        return Err(format!("`{key}` is required and was empty"));
    }
    Ok(value)
}

/// One argument as text, whatever shape the transport left it in.
///
/// `yos act` builds its arguments by running `json.loads` over every `key=value` pair, so a
/// purpose of `"120"` arrives as the number 120 and a requester of `"true"` arrives as a
/// boolean. Those are not errors worth a round trip — the caller meant the text — so they are
/// rendered rather than refused.
fn text(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.trim().to_string(),
        Some(other) => other.to_string(),
    }
}

/// The arguments the grant will be bound to.
///
/// `args_json` is published as an `object`, because an object is what every caller that spends a
/// grant sends: the dispatch's own `gate::spend_grant`, the Python SDK's, `yos act` asking on a
/// caller's behalf, and `yos act shell request_approval args_json={...}`, which binds a value by
/// its published type. It was published as `text` until the dispatch began checking types, and
/// the check found it: every grant spent from outside the shell arrived as an object for an
/// argument that said it was a string. The dispatch now refuses a string before this runs.
///
/// Both shapes are still read here, because this function does not know which door its value
/// came through, and the two must produce the same canonical form or a grant requested one way
/// and consumed the other would never match — so the canonicalisation is done once, in Rust, on
/// the parsed value.
///
/// An `agent_token` among them is taken out and not used. A token is not an argument: these are
/// what the card draws, what `record_unasked_action` writes to the audit log and what the grant is
/// bound to — and the dispatch that spends the grant takes the same key out of the action's
/// arguments first (`gate::agent_token_of`), so a grant bound without it is the grant that
/// matches. Which agent is asking rides beside the arguments and is read by `who_is_asking`.
fn args_value(raw: Option<&serde_json::Value>) -> Result<serde_json::Value, String> {
    let mut value = args_object(raw)?;
    if let Some(map) = value.as_object_mut() {
        if map.remove(yantrik_ipc_transport::gate::AGENT_TOKEN).is_some() {
            tracing::warn!("an agent token arrived inside `args_json`; it was removed and not used");
        }
    }
    Ok(value)
}

fn args_object(raw: Option<&serde_json::Value>) -> Result<serde_json::Value, String> {
    match raw {
        None | Some(serde_json::Value::Null) => Ok(serde_json::json!({})),
        Some(serde_json::Value::Object(map)) => Ok(serde_json::Value::Object(map.clone())),
        Some(serde_json::Value::String(s)) => {
            let s = s.trim();
            if s.is_empty() {
                return Ok(serde_json::json!({}));
            }
            let parsed: serde_json::Value = serde_json::from_str(s).map_err(|e| {
                format!("`args_json` is not JSON: {e}. Send the action's arguments as an object, \
                         e.g. {{\"id\": \"evt-3\"}}.")
            })?;
            if !parsed.is_object() {
                return Err(format!(
                    "`args_json` parsed as {}, not an object. The grant is bound to the action's \
                     named arguments, so it has to be an object.",
                    kind_of(&parsed)
                ));
            }
            Ok(parsed)
        }
        Some(other) => Err(format!(
            "`args_json` arrived as {}, not an object or a JSON string.",
            kind_of(other)
        )),
    }
}

fn kind_of(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod control_approvals_tests {
    #[test]
    fn a_web_address_can_be_checked_but_never_recorded_and_only_by_a_verified_agent() {
        let args = serde_json::json!({"app":"browser","action":"go","grade":"sensitive","args_json":{"url":"https://www.google.com/search?q=dal"}});
        let checked = super::decide_request(&args, &slint::Weak::default(), super::RequestKind::Check).unwrap_err();
        assert!(checked.contains("verified agent"), "a check of a go gets as far as the caller: {checked}");
        let recorded = super::decide_request(&args, &slint::Weak::default(), super::RequestKind::Unasked).unwrap_err();
        assert!(recorded.contains("Only a command"), "nothing of a go is recorded here: {recorded}");
    }

    #[test]
    fn an_unattached_caller_cannot_probe_or_record_a_command() {
        let args = serde_json::json!({"app":"shell","action":"agent_run","grade":"sensitive","args_json":{"command":"pwd"}});
        for kind in [super::RequestKind::Check, super::RequestKind::Unasked] {
            let error = super::decide_request(&args, &slint::Weak::default(), kind).unwrap_err();
            assert!(error.contains("verified agent"), "{error}");
        }
    }

    #[test]
    fn the_card_names_only_the_bound_window() {
        for (app, label) in [("terminal#2", "Mind Terminal window #2"), ("terminal", "Your Terminal window"), ("shell", "Desktop shell"), ("notes", "")] {
            let mut c = card("window", crate::approvals::Status::Pending, "codex:c-2");
            c.app = app.into();
            c.requester = "Mind Terminal window #3".into();
            let row = super::row_for(c);
            assert_eq!(row.window_label.as_str(), label);
            assert_eq!(row.app.as_str(), app);
        }
    }

    #[test]
    fn a_minds_window_is_named_one_way_and_only_in_its_own_range() {
        for (name, n) in [("terminal#2", 2), ("Terminal#2", 2), (" terminal#9999 ", 9999), ("terminal#10", 10)] {
            assert_eq!(super::window_instance(name), Some(n), "{name}");
        }
        for not in ["terminal", "terminal#0", "terminal#1", "terminal#02", "terminal#10000", "terminal#-1", "terminal#", "terminal#2x", "notes#2", "terminal#2#3"] {
            assert_eq!(super::window_instance(not), None, "{not}");
        }
        assert_eq!(super::bound_app(" Terminal#2 ").as_deref(), Some("terminal#2"));
        assert_eq!(super::window_note(2), "This is for Mind Terminal window 2, not your Terminal.", "the note claims no owner");
        assert_eq!(super::folded_for_rules("terminal#2"), "terminal", "the command and taint rules see the Terminal");
        assert_eq!(super::folded_for_rules("notes"), "notes");
        assert!(crate::taint_ask::is_sink(super::folded_for_rules("terminal#2"), "run", ""));
    }

    use std::path::{Path, PathBuf};

    /// The words that would be a granting action if one existed.
    const DECIDING: &[&str] = &["approve", "grant", "allow", "deny"];

    /// The three that may carry one, and why each is not a way to decide anything:
    /// `request_approval` asks, `approval_status` reads, `consume_approval` spends.
    const PERMITTED: &[&str] = &["request_approval", "approval_status", "consume_approval"];

    fn control_sources() -> Vec<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("control") && n.ends_with(".rs"))
                    .unwrap_or(false)
            })
            .collect();
        found.sort();
        found
    }

    /// Every `Action::new("name"` in the shell's control modules, with the file it came from.
    fn published_actions() -> Vec<(String, String)> {
        let mut out = Vec::new();
        for path in control_sources() {
            let src = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            let file = path.file_name().unwrap().to_string_lossy().to_string();
            for (index, _) in src.match_indices("Action::new(") {
                let rest = &src[index + "Action::new(".len()..];
                // The name is the first string literal after the paren, possibly on the next
                // line. Anything else is not an action declaration and is skipped.
                let Some(open) = rest.find('"') else { continue };
                if rest[..open].chars().any(|c| !c.is_whitespace()) {
                    continue;
                }
                let Some(close) = rest[open + 1..].find('"') else { continue };
                out.push((rest[open + 1..open + 1 + close].to_string(), file.clone()));
            }
        }
        out
    }

    /// The surface has no way to approve anything.
    ///
    /// This is the security property of the whole feature, and it is exactly the kind that
    /// erodes: somebody adds `allow_action` to unblock a demo, it ships, and a mind can wave
    /// its own requests through. So the check is mechanical and reads the source of every
    /// `control*.rs`, not a list somebody maintains beside them.
    #[test]
    fn approvals_published_actions_cannot_grant() {
        let actions = published_actions();
        assert!(
            actions.len() > 10,
            "only {} actions were found — the scan is not reading the control modules any more, \
             which would make this test pass by seeing nothing. Found: {actions:?}",
            actions.len()
        );

        let offenders: Vec<String> = actions
            .iter()
            .filter(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                DECIDING.iter().any(|w| lower.contains(w)) && !PERMITTED.contains(&name.as_str())
            })
            .map(|(name, file)| format!("{name} (in {file})"))
            .collect();

        assert!(
            offenders.is_empty(),
            "the shell publishes an action that reads as a decision about permission: {}\n\n\
             A caller on the socket must not be able to approve, grant, allow or deny anything — \
             that is the one thing that makes an approval card mean something. Granting is a UI \
             callback (`on_approval_allow` in control_approvals.rs) and nothing else. If this \
             action genuinely does not decide, rename it so it does not read like it does.",
            offenders.join(", ")
        );
    }

    /// And the three that are allowed are actually there.
    ///
    /// Without this, deleting the feature would make the test above pass, which is the usual
    /// way an invariant test becomes a decoration.
    #[test]
    fn approvals_the_three_asking_actions_are_published() {
        let names: Vec<String> = published_actions().into_iter().map(|(n, _)| n).collect();
        for wanted in PERMITTED {
            assert!(
                names.iter().any(|n| n == wanted),
                "`{wanted}` is not published any more; the approval flow is broken. Published: {}",
                names.join(", ")
            );
        }
    }

    /// What a caller is told to do after asking is the flow the apps run (#116): the granted id
    /// rides as `grant` on app.act and the app spends it. Telling it to consume first — what this
    /// said before — had a caller burn the grant and the app refuse it as already used.
    #[test]
    fn approvals_a_caller_is_told_to_pass_the_grant_not_to_consume_it_first() {
        for (what, text) in [
            ("request_approval's description", super::REQUEST_APPROVAL_PURPOSE),
            ("request_approval's `next`", super::REQUEST_APPROVAL_NEXT),
        ] {
            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(flat.contains("approval_status"), "{what} must say to poll: {flat}");
            assert!(flat.contains("app.act") && flat.contains("`grant"), "{what} must say to pass `grant` on app.act: {flat}");
            assert!(flat.contains("request_id"), "{what} must say the grant is the request id: {flat}");
            assert!(
                flat.contains("Do not call consume_approval first"),
                "{what} must warn off consuming before the app does: {flat}"
            );
            assert!(
                flat.contains("only for a caller that runs the action itself"),
                "{what} must say who consume_approval is still for: {flat}"
            );
            for stale in ["then consume_approval", "call consume_approval with", "consume_approval before"] {
                assert!(!flat.contains(stale), "{what} still tells the old flow (`{stale}`): {flat}");
            }
        }
    }

    /// The words a secret would arrive under, in an action name or in one of its parameters.
    const SECRET_WORDS: &[&str] =
        &["passphrase", "password", "passwd", "pin", "secret", "credential", "unlock"];

    /// Actions whose *name* may contain one of the words above, and why each is not a way in.
    ///
    /// `pin_app` pins an app tile to START. It matches because "pin" is in `SECRET_WORDS` and
    /// "pin" is what this vault's passphrase used to be called, which is exactly why the word is
    /// still watched. Kept as an explicit list of two-word justifications so that adding a
    /// genuine `unlock_vault` has to come past this constant and a reader, rather than past a
    /// regex somebody loosened to make a build go green.
    const SECRET_PERMITTED: &[&str] = &["pin_app"];

    /// Arguments whose names may contain one of those words. `pinned` is `pin_app`'s flag.
    const SECRET_PARAM_PERMITTED: &[&str] = &["pinned"];

    /// Only a person's keystrokes can supply a vault passphrase.
    ///
    /// The security property of the vault work, checked the way `approvals_published_actions_
    /// cannot_grant` checks its own: mechanically, over the source of every `control*.rs`, rather
    /// than against a list somebody remembers to update. The failure it exists to stop is the
    /// ordinary one — somebody adds `vault_unlock(passphrase=…)` so a script can bring a machine
    /// up unattended, it ships, and from then on anything that can open the shell's socket can
    /// hand the vault a guess. At that point the Argon2id wrapping is protecting a file against
    /// an attacker who is no longer reading the file.
    ///
    /// Two halves, because a passphrase could arrive as an action or as an argument to one.
    #[test]
    fn no_published_action_can_carry_a_passphrase() {
        let actions = published_actions();
        assert!(
            actions.len() > 10,
            "only {} actions were found — the scan is not reading the control modules any more, \
             which would make this test pass by seeing nothing",
            actions.len()
        );

        let offenders: Vec<String> = actions
            .iter()
            .filter(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                SECRET_WORDS.iter().any(|w| lower.contains(w))
                    && !SECRET_PERMITTED.contains(&name.as_str())
            })
            .map(|(name, file)| format!("{name} (in {file})"))
            .collect();
        assert!(
            offenders.is_empty(),
            "the shell publishes an action that reads as a way to supply or handle a secret: {}\n\n\
             A caller on the socket must not be able to unlock the vault, set its passphrase, or \
             pass one to anything. The passphrase is typed into the card in `intent_lens.slint` \
             and reaches `vault_unlock::adopt` through `wire::vault`, and there is no other way \
             in. If this action genuinely carries no secret, rename it so it does not read like \
             it does.",
            offenders.join(", ")
        );

        // And no argument of any published action is named like one either. An action called
        // `configure` taking `passphrase` would pass the half above and be exactly the hole.
        let mut param_offenders: Vec<String> = Vec::new();
        for path in control_sources() {
            let whole = std::fs::read_to_string(&path).unwrap();
            let src = whole.split("#[cfg(test)]").next().unwrap_or("").to_string();
            let file = path.file_name().unwrap().to_string_lossy().to_string();
            // `Param::text("name")`, `Param::flag("name")`, and any other constructor on Param.
            for (index, _) in src.match_indices("Param::") {
                let rest = &src[index..];
                let Some(open) = rest.find('"') else { continue };
                // Only the string literal that opens this Param, not one further down the file.
                if open > 40 {
                    continue;
                }
                let Some(close) = rest[open + 1..].find('"') else { continue };
                let name = &rest[open + 1..open + 1 + close];
                let lower = name.to_ascii_lowercase();
                if SECRET_WORDS.iter().any(|w| lower.contains(w))
                    && !SECRET_PARAM_PERMITTED.contains(&name)
                {
                    param_offenders.push(format!("{name} (in {file})"));
                }
            }
        }
        assert!(
            param_offenders.is_empty(),
            "a published action takes an argument named like a secret: {}\n\n\
             Nothing on the shell's socket may carry a passphrase, a PIN or a password, whatever \
             the action around it is called.",
            param_offenders.join(", ")
        );
    }

    /// The vault's tools do not ask a mind to relay the passphrase either.
    ///
    /// A different surface from the one above and the same rule. These tools used to take a `pin`
    /// argument whose description told the model to ask the user for it — which put the secret
    /// that protects every credential on the machine into a transcript, a context window, and
    /// whatever the answering provider keeps. Checked from the source for the same reason: this
    /// is the kind of argument somebody adds back to unblock something.
    #[test]
    fn the_vault_tools_do_not_ask_a_mind_for_the_passphrase() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../yantrik-companion-tools/src/vault.rs");
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));

        // The tool definitions are JSON literals; a parameter is a quoted key in them.
        for banned in ["\"pin\":", "\"new_pin\":", "\"current_pin\":", "\"passphrase\":"] {
            assert!(
                !src.contains(banned),
                "{} declares a {banned} parameter again.\n\n\
                 A vault passphrase must not travel through a tool call. A locked vault answers \
                 LOCKED_ANSWER and raises the desktop's own prompt; the model is told, in that \
                 answer, that it cannot carry the secret and must not ask for it.",
                path.display()
            );
        }

        // And the answer it gives instead is the recognisable one, not a generic error.
        assert!(
            src.contains("VAULT_LOCKED:"),
            "the locked-vault answer is gone from {}; a mind would be back to reading a generic \
             failure it has learned to retry",
            path.display()
        );
    }

    /// The words that would be a way to loosen the mode, or mint a session rule, if one existed.
    const MODE_WORDS: &[&str] = &["mode", "rule", "bypass", "permission", "ceiling", "private", "privacy"];

    /// The one action allowed to carry them, and why it is not a way to loosen anything:
    /// `set_mind_mode` refuses every request that would make the desktop more permissive.
    const MODE_PERMITTED: &[&str] = &["set_mind_mode"];

    /// The functions in `mind_mode` that a person's click reaches, and nothing else may.
    const PERSON_ONLY: &[&str] = &["person_set_mode", "person_add_rule", "person_revoke_rule", "person_set_private", "person_stop_bypass"];

    /// The function those callbacks are wired in. Anything else naming them is the bug.
    const CALLBACK_HOME: &str = "wire";

    /// The top-level function each line of a source file belongs to.
    ///
    /// Line-based and deliberately dumb: a top-level `fn` in this crate starts at column zero
    /// (optionally behind `pub` or `pub(crate)`), and a closure inside one never does. Brace
    /// matching would be the "proper" way and would trip over the braces inside the string
    /// literals these files are full of — `{\"id\": \"evt-3\"}` and friends.
    fn enclosing_fns(src: &str) -> Vec<String> {
        let mut current = String::from("(top level)");
        let mut out = Vec::new();
        for line in src.lines() {
            let head = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line);
            if let Some(rest) = head.strip_prefix("fn ") {
                let name: String =
                    rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    current = name;
                }
            }
            out.push(current.clone());
        }
        out
    }

    /// Only a person can make this desktop more permissive.
    ///
    /// The same property as `approvals_published_actions_cannot_grant` and the same reason for
    /// checking it mechanically: somebody adds `allow_mode` or `add_session_rule` to unblock a
    /// demo, it ships, and a mind can put the machine into bypass and then do as it likes. Two
    /// halves, because there are two ways in — publishing an action that loosens it, and calling
    /// the person-only functions from somewhere a caller on the socket can reach.
    #[test]
    fn mind_mode_only_a_person_can_raise_the_mode() {
        let actions = published_actions();
        assert!(
            actions.len() > 10,
            "only {} actions were found — the scan is not reading the control modules any more",
            actions.len()
        );

        let offenders: Vec<String> = actions
            .iter()
            .filter(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                MODE_WORDS.iter().any(|w| lower.contains(w))
                    && !MODE_PERMITTED.contains(&name.as_str())
            })
            .map(|(name, file)| format!("{name} (in {file})"))
            .collect();
        assert!(
            offenders.is_empty(),
            "the shell publishes an action that reads as a change to what the mind may do \
             unasked: {}\n\n\
             A caller on the socket must not be able to loosen the mode or mint a session rule. \
             `set_mind_mode` is the only published action about modes and it can only TIGHTEN. \
             If this action genuinely cannot loosen anything, rename it so it does not read like \
             it can.",
            offenders.join(", ")
        );

        // And the person-only functions are called from exactly one place: the callback wiring.
        for path in control_sources() {
            let whole = std::fs::read_to_string(&path).unwrap();
            // The published surface is the code, not the tests. This module's own test block
            // names these functions in a constant, and a test asserting about a name is not a
            // caller of it.
            let src = whole.split("#[cfg(test)]").next().unwrap_or("").to_string();
            let file = path.file_name().unwrap().to_string_lossy().to_string();
            let owners = enclosing_fns(&src);
            for (index, line) in src.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for wanted in PERSON_ONLY {
                    if !line.contains(wanted) {
                        continue;
                    }
                    assert_eq!(
                        owners[index], CALLBACK_HOME,
                        "{file}:{} calls `{wanted}` from `{}`. It may only be called from \
                         `{CALLBACK_HOME}`, where the callers are Slint callbacks a person's \
                         click arrives on. Anything reachable from an action handler makes the \
                         mode chip decorative.",
                        index + 1,
                        owners[index],
                    );
                }
            }
        }
    }

    /// The administrator's standing rules are read once, when the shell starts, and nothing a
    /// caller on the socket reaches can read them again, add one, or re-arm one the person
    /// suspended (Pranab, 15 October 2026). A re-read a mind could trigger would let whoever can
    /// write a file choose the moment it took effect; an action that set one would be a mind
    /// minting its own standing yes.
    ///
    /// So no `control*.rs` names the loader or the setter, outside its tests — and inside
    /// `mind_mode.rs` the loader has exactly one caller, `modes`, which builds the shell's one
    /// `Modes` behind a `OnceLock`. The ✕ (`person_revoke_rule`) is already held to the callback
    /// wiring by `mind_mode_only_a_person_can_raise_the_mode`.
    #[test]
    fn mind_mode_no_control_path_reaches_the_standing_rules_loader() {
        const LOADER: &[&str] = &[
            "load_standing_rules",
            "standing_rules_from",
            "parse_standing_rules",
            "with_standing_rules",
            "STANDING_RULES_PATH",
        ];
        for path in control_sources() {
            let whole = std::fs::read_to_string(&path).unwrap();
            let src = whole.split("#[cfg(test)]").next().unwrap_or("");
            let file = path.file_name().unwrap().to_string_lossy().to_string();
            for (index, line) in src.lines().enumerate() {
                for name in LOADER {
                    assert!(
                        !line.contains(name),
                        "{file}:{} names `{name}`. The standing rules are read once, at the \
                         shell's start, from root's file; nothing on the socket may read, add or \
                         re-arm them.",
                        index + 1
                    );
                }
            }
        }

        let mind_mode = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mind_mode.rs");
        let whole = std::fs::read_to_string(&mind_mode).unwrap();
        let src = whole.split("#[cfg(test)]").next().unwrap_or("");
        let owners = enclosing_fns(src);
        for call in ["load_standing_rules()", ".with_standing_rules("] {
            let callers: Vec<String> = src
                .lines()
                .enumerate()
                .filter(|(_, line)| !line.trim_start().starts_with("//") && !line.contains("fn "))
                .filter(|(_, line)| line.contains(call))
                .map(|(index, _)| owners[index].clone())
                .collect();
            assert_eq!(
                callers,
                vec!["modes".to_string()],
                "`{call}` is called once, from `modes`, which builds the shell's one `Modes`"
            );
        }
    }

    /// And `set_mind_mode` is actually published, so deleting it cannot make the scan pass.
    #[test]
    fn mind_mode_the_tightening_action_is_published() {
        let names: Vec<String> = published_actions().into_iter().map(|(n, _)| n).collect();
        // `show_mind_audit` is here because it is what the "See what it did" button on the
        // "Bypass ended" notification calls. The shell presses that button on the sender's own
        // control surface, so deleting the action would leave a button that silently does
        // nothing — and a dead control on a notification about permissions is worse than none.
        for wanted in ["set_mind_mode", "record_unasked_action", "show_mind_audit"] {
            assert!(
                names.iter().any(|n| n == wanted),
                "`{wanted}` is not published any more. Published: {}",
                names.join(", ")
            );
        }
    }

    /// #184: what `show_mind_audit` opens, a caller can put away — `close_mind_menu`, graded
    /// `safe` like the action that opened it — and read whether it is still there.
    #[test]
    fn what_show_mind_audit_opens_a_caller_can_close_and_see() {
        let names: Vec<String> = published_actions().into_iter().map(|(n, _)| n).collect();
        assert!(names.iter().any(|n| n == "close_mind_menu"), "close_mind_menu is published: {}", names.join(", "));

        // Its grade is `safe`: the declaration's own `.risk`, before the next action begins.
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_approvals.rs")).unwrap();
        let src = src.split("#[cfg(test)]").next().unwrap();
        let at = src.find("\"close_mind_menu\",").expect("the declaration");
        let own = &src[at..];
        // To the next action, or to the end of `actions` when it is the last.
        let own = &own[..own.find("Action::new(").or_else(|| own.find("\n}\n")).unwrap_or(own.len())];
        assert!(own.contains(".risk(\"safe\")"), "close_mind_menu is graded safe");
        // It closes all of it, the two sub-panels with it, and opens nothing.
        for set in ["set_mind_menu_open(false)", "set_mind_menu_confirming(false)", "set_mind_menu_audit_open(false)"] {
            assert!(own.contains(set), "close_mind_menu does not {set}");
        }
        assert!(!own.contains("(true)"), "close_mind_menu opens nothing");

        // `describe shell` says whether it is open, and which part of it is showing.
        let control = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control.rs")).unwrap();
        let control: String = control.split("#[cfg(test)]").next().unwrap().split_whitespace().collect();
        assert!(
            control.contains(".with(\"mind_menu\",crate::control_approvals::mind_menu_for_describe("),
            "describe shell publishes `mind_menu`"
        );
    }

    #[test]
    fn describe_says_whether_the_mode_menu_is_open_and_what_it_shows() {
        use super::mind_menu_for_describe as menu;
        // As `show_mind_audit` leaves it, over the desktop.
        let audit = menu(true, true, false, 1);
        assert_eq!(audit["open"], true);
        assert_eq!(audit["showing"], "the record of unasked actions");
        assert_eq!(audit["close_with"], "close_mind_menu");
        assert_eq!(menu(true, false, false, 34)["showing"], "the modes");
        assert_eq!(menu(true, true, true, 7)["showing"], "bypass confirmation");
        // Put away.
        let closed = menu(false, false, false, 1);
        assert_eq!((closed["open"].clone(), closed["showing"].clone()), (serde_json::json!(false), serde_json::Value::Null));
        // Never drawn over boot, onboarding, lock or login, so never open there.
        for screen in [0, 2, 3, 32] {
            assert_eq!(menu(true, true, false, screen)["open"], false, "screen {screen}");
        }
    }

    /// The menu belongs to the screen it was opened over: changing screen closes it and its
    /// sub-panels, whatever moved the screen. The behaviour itself is exercised on the real
    /// component by tests/ui-preview (`verify-mind-panel`); this pins where it lives.
    #[test]
    fn changing_screen_puts_the_mode_menu_away() {
        let app = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../yantrik-ui-slint/ui/app.slint")).unwrap();
        let at = app.find("changed current-screen =>").expect("app.slint closes the menu when the screen changes");
        let body = &app[at..at + app[at..].find('}').unwrap()];
        for set in ["root.mind-menu-open = false;", "root.minds-panel-open = false;", "root.taskbar-menu-open = false;", "root.ai-quick-switcher-open = false;"] {
            assert!(body.contains(set), "the screen change does not `{set}`: {body}");
        }
        // The confirmation and the audit view are the menu's children: they clear whenever the
        // menu closes, by whatever path, from the property's own `changed` handler (#1709).
        let at = app.find("changed mind-menu-open =>").expect("the menu's own close handler");
        let handler = &app[at..at + app[at..].find("changed minds-panel-open").unwrap()];
        for set in ["root.mind-menu-confirming = false;", "root.mind-menu-audit-open = false;"] {
            assert!(handler.contains(set), "closing the menu does not `{set}`: {handler}");
        }
    }

    /// The card always has a verified row, and it is never empty.
    ///
    /// A blank here would read as "nothing to report", which is the opposite of what an
    /// unidentifiable caller means — and the row would collapse, which is how this card lost its
    /// header off the top of the screen the first time it ran on a real machine.
    /// The grade a caller declares is checked against the one the app publishes.
    #[test]
    fn approvals_an_understated_grade_is_corrected_and_said_out_loud() {
        use super::grade_note;

        // The case this exists for: a `dangerous` action declared as something routine. The
        // decision below runs on the published grade, and the card says the caller lied about it.
        let said = grade_note("standard", "dangerous");
        assert!(said.contains("standard"), "{said}");
        assert!(said.contains("dangerous"), "{said}");
        assert!(said.chars().count() <= super::NOTE_CHARS + 1, "{said}");
        assert!(!said.contains('\n'), "one card row: {said}");

        // Over-declaring is said too — the card is about to show a grade the caller did not name
        // and a person comparing the two should not have to wonder which is which.
        assert!(!grade_note("dangerous", "standard").is_empty());

        // Agreement is silent, in either spelling. The bridge sends the app's own grade, so this
        // is the ordinary path and it must add nothing to the card.
        assert_eq!(grade_note("sensitive", "sensitive"), "");
        assert_eq!(grade_note(" Sensitive ", "sensitive"), "");
    }

    /// `request_approval` acts on EVERY outcome of the decision table, not only plan mode.
    ///
    /// The gap this closes: a caller that skipped the bridge used to get a card raised for an
    /// action graded above `tool_permission` — a question no answer could satisfy, because the
    /// app's own runtime refuses it whatever the person clicks. The refusals here are the ones
    /// `mind_mode::decide` makes, relayed verbatim, so a mind that came through the bridge and
    /// one that came straight to the socket hear one story.
    #[test]
    fn approvals_the_shell_asks_only_what_the_decision_table_says_to_ask() {
        use crate::mind_mode::{Decision, Mode, Modes};
        use std::time::Instant;

        // Every outcome the shared vectors name (`deploy/yantrik-os/mind-mode-vectors.json`),
        // at least once each: what the mode decides, and what this handler does about it.
        let cases: [(&str, Mode, &str, &str, &str); 6] = [
            // outcome         mode         ceiling      published grade  what the shell does
            ("run", Mode::Auto, "dangerous", "standard", "no card"),
            // `auto` runs a `sensitive` action without asking, and `ask` mode would have raised
            // a card for it — which is exactly what `run_logged` means and what the audit is
            // for. Not driven through `bypass` here because `Modes::new` refuses to construct
            // one: a machine must never come up in bypass, so only a person's click enters it.
            ("run_logged", Mode::Auto, "dangerous", "sensitive", "no card"),
            ("ask", Mode::Ask, "dangerous", "sensitive", "card"),
            ("refuse_grade", Mode::Ask, "dangerous", "catastrophic", "refused"),
            ("refuse_ceiling", Mode::Auto, "standard", "dangerous", "refused"),
            ("refuse_mode", Mode::Plan, "dangerous", "standard", "refused"),
        ];

        for (outcome, mode, ceiling, published, expected) in cases {
            let modes = Modes::new(mode);
            // `false`: these cases are about the grade. The app's own sentence about undoing
            // gets its own assertion below, because it is what decides `calendar.delete_event`
            // on a real machine.
            let decision =
                modes.decide("", published, "calendar", "delete_event", false, ceiling, Instant::now());

            // The shape `request_approval` branches on. Kept beside the table it is derived from
            // so a fourth outcome cannot be added to `decide` without this failing to classify.
            let did = match &decision {
                Decision::Refuse { .. } => "refused",
                Decision::Run { .. } => "no card",
                Decision::Ask => "card",
            };
            assert_eq!(
                did, expected,
                "`{outcome}` (mode {mode:?}, ceiling {ceiling}, graded {published}) must be \
                 {expected}, and the handler branches on exactly these three variants"
            );

            // And a refusal is relayed word for word, never reworded into something a mind
            // would read as a transport failure worth retrying.
            if let Decision::Refuse { why } = &decision {
                assert!(!why.is_empty());
                assert!(
                    why.contains("not a level this OS defines")
                        || why.contains("tool_permission")
                        || why.contains("plan mode"),
                    "a refusal this handler relays has to be one of the three the table makes: \
                     {why}"
                );
            }
        }

        // The whole point of looking the grade up: a `dangerous` action declared `standard` is
        // decided as `dangerous`. Declared, it would have been run without a card in auto mode;
        // published, the same machine refuses it outright under a `standard` ceiling.
        let auto = Modes::new(Mode::Auto);
        let claimed = auto.decide("", "standard", "files", "delete", false, "standard", Instant::now());
        let published =
            auto.decide("", "dangerous", "files", "delete", false, "standard", Instant::now());
        assert!(matches!(claimed, Decision::Run { .. }), "what the lie would have bought");
        assert!(
            matches!(&published, Decision::Refuse { why } if why.contains("tool_permission")),
            "and what the published grade actually decides: {published:?}"
        );
        assert!(!super::grade_note("standard", "dangerous").is_empty(), "and the card says so");

        // And the same argument for the sentence beside the grade. `request_approval` takes a
        // `purpose` argument; a caller that omitted it used to talk this handler into answering
        // `not_needed` for `calendar.delete_event` on a desktop in `auto` — which is the whole
        // of the defect, reachable from the socket without the bridge. The handler reads the
        // purpose the app publishes, so leaving it out changes nothing.
        let unsaid = auto.decide("", "sensitive", "calendar", "delete_event", false, "dangerous", Instant::now());
        let published = auto.decide("", "sensitive", "calendar", "delete_event", true, "dangerous", Instant::now());
        assert!(matches!(unsaid, Decision::Run { .. }), "what saying nothing would have bought");
        assert_eq!(published, Decision::Ask, "and what the app's own sentence decides");
        assert!(
            crate::approvals::unrecoverable("Take an event off the calendar. It is not recoverable"),
            "which is the sentence Calendar actually publishes today"
        );
    }

    #[test]
    fn approvals_an_unidentified_caller_never_renders_a_blank_row() {
        use crate::approvals::{Card, Status, Verified};
        use slint::Model;

        let card = |verified: Verified| {
            let purpose = "Delete a file. It is not recoverable.";
            Card {
                id: "appr-1".into(),
                requester: "an unnamed caller".into(),
                verified,
                app: "files".into(),
                action: "delete".into(),
                grade: "dangerous".into(),
                purpose: purpose.into(),
                summary: crate::approvals::summary_of(purpose),
                args: vec!["name: taxes.pdf".into()],
                // Files names no handle here — `name: taxes.pdf` is already the thing itself —
                // so the naming row is empty, and this is the ordinary path on the card (#54).
                target: String::new(),
                explained: String::new(),
                warning: "The app says this cannot be undone.".into(),
                said: String::new(),
                open_ended: false,
                caller_says: String::new(),
                can_session: false,
                wording: Default::default(),
                status: Status::Pending,
                record: String::new(),
                decided_at: String::new(),
                session: false,
                was: None,
                age_secs: 3,
            }
        };

        // A request that brought words of its own has them on the card: its buttons, and an
        // identity row that is not "a recipe step" and not the caller's; none of it offers a
        // standing yes. A card that did not is as it always was.
        let plain = super::row_for(card(Verified::default()));
        assert_eq!(plain.decline_label, "", "the card's own \"Decline\"");
        let mut worded = card(Verified { raised_by_desktop: true, ..Verified::default() });
        worded.wording = crate::approvals::Wording {
            confirm: "Stop".into(),
            decline: "Keep going".into(),
            asker: "Asked from the Mind desk in Mind View \u{b7} a Mind can press that button too".into(),
            once_only: true,
        };
        let row = super::row_for(worded);
        assert_eq!((row.confirm_label.as_str(), row.decline_label.as_str()), ("Stop", "Keep going"));
        assert_eq!(row.identity, "Asked from the Mind desk in Mind View \u{b7} a Mind can press that button too");
        assert!(!row.identity.contains("recipe"), "it was not a recipe step");

        let nothing = super::row_for(card(Verified::default()));
        assert_eq!(nothing.verified, "could not be identified");
        assert_eq!(nothing.discrepancies.row_count(), 0);

        let known = super::row_for(card(Verified {
            line: "hermes_cli gateway (pid 696) \u{b7} the attached mind".into(),
            exe: "/home/pranab/hermes-agent/venv/bin/python".into(),
            pid: 696,
            attached_mind: "Hermes Agent".into(),
            mind_by_pid: true,
            discrepancies: vec![
                "\u{201c}Hermes Agent\u{201d} is attached here \u{2014} this is not it.".into(),
                "The caller called this `standard`; the app publishes `dangerous`.".into(),
            ],
            agent: String::new(),
            from_terminal: false,
            catalogue_identity: None,
            raised_by_desktop: false,
            turn: None,
            caller: String::new(),
            asked_with: String::new(),
        }));
        assert!(known.verified.contains("pid 696"), "{}", known.verified);
        // Both disagreements survive. Concatenating them into one elided row would have shown
        // the first and silently dropped the one that changes what the machine does.
        assert_eq!(known.discrepancies.row_count(), 2);
        // Every row is one line: the card's height is arithmetic, not a measurement.
        assert!(!known.verified.contains('\n'));
        for i in 0..known.discrepancies.row_count() {
            let row = known.discrepancies.row_data(i).unwrap();
            assert!(!row.contains('\n'), "{row}");
        }
    }

    /// The row the card draws carries the app's whole sentence, and no warning the shell cannot
    /// stand behind.
    ///
    /// The two cards of 22 September, rebuilt from the store outward: `studio.set_backend` with
    /// `kind: fake` and with `kind: openai-images`. Both showed "…the sentences typed into this
    /// app will leav… (585 characters in full)" — cut mid-word at the clause that said why the
    /// grade is `sensitive`, and identical in the direction that stops anything leaving. What
    /// reaches the Slint row now is the sentence as Studio published it, and the two rows differ
    /// where they truly differ: in the argument box.
    #[test]
    fn approvals_the_row_says_the_whole_purpose_and_differs_by_argument() {
        use crate::approvals::{Store, Verified};
        use slint::Model;
        use std::time::Instant;

        // Verbatim from `yos describe studio`; 585 characters.
        let purpose = "Choose where pictures are made from now on, and write that choice down in \
            the configuration file. Graded `sensitive` because it decides where every later \
            prompt goes: naming a hosted service means the sentences typed into this app will \
            leave this machine and may cost money. `generate` and `variations` are regraded the \
            moment this lands, so a caller cannot point Studio at a service and generate in the \
            same breath under the old, local grade. No key is taken here — only the NAME of an \
            environment variable that holds one, which is read at call time and never stored, \
            logged or shown.";
        assert_eq!(purpose.chars().count(), 585);

        let mut store = Store::new();
        let now = Instant::now();
        let mut row = |args: serde_json::Value| {
            let id = store
                .request("claude-code 2.1.276", Verified::default(), "studio", "set_backend",
                    args, "sensitive", purpose, "", "", now, "19:32")
                .unwrap()
                .id;
            let card = store.pending(now).into_iter().find(|c| c.id == id).unwrap();
            super::row_for(card)
        };
        let back = row(serde_json::json!({"kind": "fake"}));
        let away = row(serde_json::json!({
            "kind": "openai-images", "model": "gpt-image-1", "api_key_env": "OPENAI_API_KEY"
        }));

        for shown in [&back, &away] {
            assert_eq!(shown.purpose.as_str(), purpose, "the sentence, whole");
            assert!(!shown.purpose.contains("characters in full"), "{}", shown.purpose);
            assert_eq!(
                shown.summary.as_str(),
                "Choose where pictures are made from now on, and write that choice down in the \
                 configuration file.",
                "the row also carries the one line the card leads with (#218)"
            );
            // Nothing in red. The shell knows the grade and the app's sentence; it does not know
            // what `fake` or `openai-images` means to Studio, so a hosted-service warning of its
            // own would be the OS vouching for something it has not established — in the safe
            // direction as much as the other one.
            assert_eq!(shown.warning.as_str(), "");
        }
        assert_eq!(back.args.row_count(), 1);
        assert_eq!(back.args.row_data(0).unwrap().as_str(), "kind: fake");
        assert_eq!(away.args.row_count(), 3);
        assert_eq!(away.args.row_data(1).unwrap().as_str(), "kind: openai-images");
    }

    /// The arguments a grant binds to survive both ways they can arrive.
    #[test]
    fn approvals_args_json_is_accepted_as_object_or_string() {
        use super::args_value;
        let as_object = serde_json::json!({"id": "evt-3", "confirm": true});
        let as_string = serde_json::Value::String(r#"{"confirm":true,"id":"evt-3"}"#.into());

        let from_object = args_value(Some(&as_object)).expect("an object is what yos act sends");
        let from_string = args_value(Some(&as_string)).expect("a string is what raw JSON-RPC sends");
        assert_eq!(
            crate::approvals::canonical(&from_object),
            crate::approvals::canonical(&from_string),
            "the two transports have to bind to the same grant"
        );

        assert_eq!(args_value(None).unwrap(), serde_json::json!({}));
        assert_eq!(
            args_value(Some(&serde_json::Value::String(String::new()))).unwrap(),
            serde_json::json!({})
        );

        let err = args_value(Some(&serde_json::Value::String("[1,2]".into())))
            .expect_err("a list is not a set of named arguments");
        assert!(err.contains("not an object"), "{err}");

        let err = args_value(Some(&serde_json::Value::String("id=evt-3".into())))
            .expect_err("key=value is not JSON");
        assert!(err.contains("not JSON"), "{err}");
    }

    /// A token is not an argument: one put inside `args_json` is taken out before the card draws
    /// the arguments, the audit writes them or the grant is bound to them — and the grant then
    /// matches the dispatch, which takes the same key out of the action's arguments.
    #[test]
    fn approvals_a_token_inside_the_arguments_never_reaches_the_card_the_log_or_the_grant() {
        use super::args_value;
        let token = "0123456789abcdef0123456789abcdef";
        for raw in [
            serde_json::json!({"command": "ls", "agent_token": token}),
            serde_json::Value::String(format!(r#"{{"command":"ls","agent_token":"{token}"}}"#)),
        ] {
            let bound = args_value(Some(&raw)).unwrap();
            assert_eq!(bound, serde_json::json!({"command": "ls"}));
            let rows = crate::approvals::args_rows(&bound);
            assert!(!rows.join(" ").contains(token), "{rows:?}");
        }
    }

    /// Round 8: the card is the chat's agent's, and the grant is spent by the one that called: the verified caller is kept on the request
    /// beside the card's agent, from the token and nothing the request says, and `grant_belongs` is the one rule, untouched.
    #[test]
    fn approvals_the_caller_is_kept_beside_the_chats_agent_for_the_spend() {
        let production = include_str!("control_approvals.rs").split("#[cfg(test)]").next().unwrap();
        let asking = production.split("pub(crate) fn who_is_asking(").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(asking.contains("verified.caller = crate::asked_as::spender(caller, &verified.agent)"), "set beside the card's agent");
        assert!(asking.contains("calling.as_ref().and_then(|who| who.as_ref().ok())"), "from the believed token alone");
        let belongs = production.split("fn grant_belongs(").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(belongs.contains("yantrik_ipc_transport::gate::grant_belongs(id, asked_for, seen, app, action)"), "the rule is not loosened");
    }

    /// The agent on a card comes from the token, and only a believed one: a token that did not
    /// check out puts the card in no pane and says so, in a line that carries nothing of it.
    #[test]
    fn approvals_the_agent_on_a_card_is_the_one_its_token_names_or_none() {
        use super::agent_fact;
        use crate::asked_as::UNBELIEVED_TOKEN;
        use crate::agents::AgentId;
        assert_eq!(agent_fact(None), (String::new(), None), "no token: the Lens alone, as always");
        assert_eq!(agent_fact(Some(Ok(AgentId("pi:c-7f3a91".into())))), ("pi:c-7f3a91".to_string(), None));
        let (agent, doubt) = agent_fact(Some(Err("token 0123abcd was not issued to the process 4242".into())));
        assert_eq!(agent, "", "a token that was not believed names no agent");
        assert_eq!(doubt.as_deref(), Some(UNBELIEVED_TOKEN));
        assert!(!UNBELIEVED_TOKEN.contains("0123") && UNBELIEVED_TOKEN.chars().count() < 70, "one line, nothing of the token");
        // Drawn in a pane only for a named agent.
        assert!(!super::draw_in_pane("", "appr-1", "shell", "agent_run"));
    }

    /// A child starts with no grants: a request id asked for one agent spends for nobody else.
    #[test]
    fn approvals_one_agent_cannot_spend_anothers_grant() {
        use super::grant_belongs;
        use crate::agents::AgentId;
        let parent = Some(Ok(AgentId("pi:c-parent".into())));
        let child = Some(Ok(AgentId("pi:c-child1".into())));
        let (app, action) = ("notes", "create_note");
        assert!(grant_belongs("appr-1", "pi:c-parent", &parent, app, action).is_ok(), "the agent that asked spends it");
        let err = grant_belongs("appr-1", "pi:c-parent", &child, app, action).unwrap_err();
        assert!(err.contains("not handed from one agent to another") && err.contains("pi:c-parent"), "{err}");
        assert!(grant_belongs("appr-2", "", &child, app, action).is_err(), "nor one the person asked for");
        assert!(grant_belongs("appr-1", "pi:c-parent", &Some(Err("no".into())), app, action).is_err(), "a token not believed spends nothing");
        assert!(grant_belongs("appr-1", "pi:c-parent", &None, app, action).is_ok(), "a caller that runs as no agent, as before — an app's dispatch forwards the claim it was handed (#182), and the Python surfaces spend with none until #466");
        // `send_mail` is strict: leaving the token out is not the companion (#1348).
        let err = grant_belongs("appr-1", "pi:c-parent", &None, "shell", "send_mail").unwrap_err();
        assert!(err.contains("not for the agent making this call") && err.contains("agent `pi:c-parent`"), "{err}");
        assert!(grant_belongs("appr-1", "pi:c-parent", &parent, "shell", "send_mail").is_ok());
        assert!(grant_belongs("appr-3", "", &None, "shell", "send_mail").is_ok(), "the companion's own grant, spent with no agent");
    }

    /// The approval card may show an agent's logo only for a caller this machine confirmed (#1745).
    #[test]
    fn the_card_says_a_caller_is_confirmed_only_when_the_machine_confirmed_it() {
        use crate::approvals::Verified;
        let with = |v: Verified, asker: &str| {
            let mut c = card("appr-9", crate::approvals::Status::Pending, "pi:c-1");
            c.verified = v;
            c.wording.asker = asker.into();
            crate::control_approvals::row_for(c).caller_confirmed
        };
        let confirmed = Verified { agent: "pi:c-1".into(), pid: 812, exe: "/usr/bin/bash".into(), ..Verified::default() };
        assert!(with(confirmed.clone(), ""));
        assert!(!with(Verified { pid: 0, ..confirmed.clone() }, ""), "nothing established: not confirmed");
        assert!(!with(Verified { raised_by_desktop: true, ..confirmed.clone() }, ""), "a card the shell raised is not a confirmed process");
        assert!(!with(confirmed, "Asked by the shell"), "a shell-written asker line stands in for the fact: no mark");
    }

    fn card(id: &str, status: crate::approvals::Status, agent: &str) -> crate::approvals::Card {
        use crate::approvals::{Card, Verified};
        Card {
            id: id.into(),
            requester: "pi 0.87".into(),
            verified: Verified { agent: agent.into(), ..Verified::default() },
            app: "files".into(),
            action: "delete".into(),
            grade: "sensitive".into(),
            purpose: "Delete a file. It is not recoverable.".into(),
            summary: crate::approvals::summary_of("Delete a file. It is not recoverable."),
            args: vec![],
            target: String::new(),
            explained: String::new(),
            warning: String::new(),
            said: String::new(),
            open_ended: false,
            caller_says: String::new(),
            can_session: false,
            wording: Default::default(),
            status,
            record: String::new(),
            decided_at: String::new(),
            session: false,
            was: None,
            age_secs: 3,
        }
    }

    /// #1664: a waiting card is republished (and the window repainted) only when what it draws
    /// changes. The seconds are not drawn — the expiry line moves once a minute.
    #[test]
    fn approvals_a_waiting_card_is_not_republished_between_two_minutes() {
        use crate::approvals::Status;
        let at = |secs: u64| {
            let mut c = card("appr-1", Status::Pending, "pi:c-1");
            c.age_secs = secs;
            vec![c]
        };
        let ttl = crate::approvals::REQUEST_TTL.as_secs();
        // Every second inside one drawn expiry line gives one fingerprint.
        let first = super::fingerprint(&at(1), "");
        for secs in 1..=59u64.min(ttl) {
            let same_line = super::age_shown(&at(secs)[0]) == super::age_shown(&at(1)[0]);
            if same_line {
                assert_eq!(super::fingerprint(&at(secs), ""), first, "second {secs} redrew nothing");
            }
        }
        assert_eq!(super::fingerprint(&at(1), ""), super::fingerprint(&at(59), ""),
            "second 1 and second 59 draw the same line");
        // When the line changes, the fingerprint does, so the screen is still updated.
        let line = |s| super::age_shown(&at(s)[0]);
        let moved = (1..ttl).find(|s| line(*s) != line(1)).expect("the line moves before expiry");
        assert_ne!(super::fingerprint(&at(moved), ""), first);
        // A decided card carries no age.
        let mut done = card("appr-2", Status::Granted, "pi:c-1");
        done.age_secs = 5;
        let a = super::fingerprint(&[done.clone()], "");
        done.age_secs = 50;
        assert_eq!(a, super::fingerprint(&[done], ""));
    }

    /// #212: a card shown twice — once in the pane, once in the floating popup — was a card
    /// nobody could tell was one question or two. One place answers it now: the pane when the
    /// agent's own pane is on screen, the popup otherwise, and never neither.
    #[test]
    fn approvals_a_card_the_pane_answers_is_not_in_the_popup_too() {
        use crate::approvals::Status;

        // As `cards()` returns them: the decided records first, then the pending, oldest first.
        let cards = vec![
            card("appr-0", Status::Granted, "pi:c-1"),
            card("appr-1", Status::Pending, "pi:c-1"),
            card("appr-2", Status::Pending, "deepseek:c-2"),
        ];
        let ids = |pane: &str| {
            super::cards_for_screen(&cards, pane).into_iter().map(|c| c.id.as_str()).collect::<Vec<_>>()
        };

        // No pane on screen: the oldest pending is in front, exactly as before.
        assert_eq!(ids(""), ["appr-0", "appr-1"]);
        // The pane is pi's agent: its own card is answered there, and the popup takes the next
        // one — a second request is never left without a place on screen.
        assert_eq!(ids("pi:c-1"), ["appr-0", "appr-2"]);
        // A pane for another agent changes nothing about pi's card.
        assert_eq!(ids("deepseek:c-2"), ["appr-0", "appr-1"]);
        // The only card waiting is the pane's own: the popup keeps the records and no card.
        let alone = vec![card("appr-9", Status::Pending, "pi:c-1")];
        assert!(super::cards_for_screen(&alone, "pi:c-1").is_empty());
        assert_eq!(super::cards_for_screen(&alone, "").len(), 1);
        // A card with no verified agent is in no pane, whatever is on screen.
        let nobody = vec![card("appr-8", Status::Pending, "")];
        assert_eq!(super::cards_for_screen(&nobody, "pi:c-1").len(), 1);

        // Walking to or from the pane is a change the once-a-second tick has to republish.
        assert_ne!(
            super::fingerprint(&cards, ""),
            super::fingerprint(&cards, "pi:c-1"),
            "the same cards with a different pane must not look unchanged"
        );
        assert_eq!(super::fingerprint(&cards, "pi:c-1"), super::fingerprint(&cards, "pi:c-1"));

        // And the two halves stay in step: the popup leaves out exactly the cards the pane draws
        // live buttons for, so a request is never hidden from both places at once.
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_approvals.rs")).unwrap();
        let src = src.split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("!pane.is_empty() && card.verified.agent == pane"), "the popup matches the pane by the verified agent alone");
        assert!(src.contains("ui.get_current_screen() == crate::wire::agents::SCREEN"), "only the Agents screen has a pane");
        assert!(src.contains("!on_agents_screen || !detail_open"), "the workroom's pages are not a pane: no session is on screen");
        let wire = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wire/agents.rs")).unwrap();
        let wire = wire.split("#[cfg(test)]").next().unwrap();
        assert!(wire.contains("c.verified.agent == a.meta.id.0"), "the pane's live buttons are the same predicate");
    }

    /// The popup hides an agent's card only while that agent's run is open over the Agents screen
    /// (review of #584, finding 3). Every other state leaves the card in the popup, so a request
    /// is never hidden from both places.
    #[test]
    fn the_popup_hides_a_card_only_while_its_runs_pane_is_open() {
        use crate::approvals::Status;
        // Open run of a chat: the agent is the key's agent.
        assert_eq!(super::pane_agent_of(true, true, "pi:c-1#3"), "pi:c-1");
        assert_eq!(super::pane_agent_of(true, true, "pi:c-1"), "pi:c-1");
        // The workroom's pages (shelf, desks, Needs you, History) are not a pane.
        assert_eq!(super::pane_agent_of(true, false, "pi:c-1"), "", "no run open: the shelf's request is answered in the popup");
        // The flag left true while the key was cleared, or the screen is elsewhere: nothing is
        // drawn in a pane, so nothing is hidden from the popup.
        assert_eq!(super::pane_agent_of(true, true, ""), "");
        assert_eq!(super::pane_agent_of(false, true, "pi:c-1"), "");
        // And a card is in the pane only for the agent the pane shows.
        assert!(!super::in_the_pane(&card("appr-1", Status::Pending, "pi:c-2"), &super::pane_agent_of(true, true, "pi:c-1")));
        assert!(!super::in_the_pane(&card("appr-1", Status::Pending, "pi:c-1"), &super::pane_agent_of(true, false, "pi:c-1")));
    }

    /// A mind's conversation hosts only the requests that mind raised (sign-off item 6, 4
    /// October): a terminal program's card drawn in the Lens read as the mind asking. Matched on
    /// the verified agent alone, as the pane is; everything else stays the top-right card's, and
    /// an open Lens hides that card only when the card is the Lens's own.
    #[test]
    fn the_lens_hosts_only_its_own_minds_requests() {
        use crate::approvals::Status;
        let cards = vec![
            card("appr-0", Status::Granted, "hermes:main"),
            card("appr-1", Status::Granted, ""),
            card("appr-2", Status::Pending, "pi:c-7"),
        ];
        let on_screen = super::cards_for_screen(&cards, "");
        let ids = |lens: &str| super::cards_for_lens(&on_screen, lens).into_iter().map(|c| c.id.as_str()).collect::<Vec<_>>();
        // Hermes's Lens: its own record, and neither a callerless record nor pi's waiting card.
        assert_eq!(ids("hermes:main"), ["appr-0"]);
        // pi's agent is not the Lens's mind even when pi is the one answering: `pi:main` is.
        assert_eq!(ids("pi:main"), Vec::<&str>::new());
        // No harness: the Lens hosts nothing, so every card is the corner's.
        assert_eq!(ids(""), Vec::<&str>::new());
        assert!(!super::in_the_lens(&card("appr-9", Status::Pending, ""), ""), "no agent is no Lens's");
        assert!(super::in_the_lens(&card("appr-9", Status::Pending, "pi:main"), "pi:main"));

        // The overlay hides for the Lens only on the Lens's own card.
        let app = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../yantrik-ui-slint/ui/app.slint")).unwrap();
        assert!(
            app.contains("!(root.lens-open && root.lens-chat-mode && root.current-screen == 1 && root.approval-in-lens)"),
            "the top-right card steps aside for an open Lens only when the Lens hosts the card"
        );
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_approvals.rs")).unwrap();
        let src = src.split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("!lens.is_empty() && card.verified.agent == lens"), "the Lens matches by the verified agent alone");
        // The once-a-second republish writes into the models on screen rather than replacing
        // them, so a card a person is reading — scrolled, read to its end — is not rebuilt.
        assert!(src.contains("crate::models::update(ui.get_pending_approvals(), in_front"), "the corner card is updated in place");
        assert!(src.contains("crate::models::update(ui.get_approvals(), shown"), "the Lens's cards are updated in place");
    }

    /// Everything that clears the selected run also closes the pane, so `detail_open` cannot
    /// outlive its run: `refresh` closes it whenever nothing is selected or the run is gone, and
    /// every place that clears the selection goes through it (`leave_run`, `on_back`, a close from
    /// another door).
    #[test]
    fn nothing_that_clears_the_selection_leaves_the_pane_flag_open() {
        let wire = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wire/agents.rs")).unwrap();
        let wire = wire.split("#[cfg(test)]").next().unwrap();
        let refresh = wire.find("fn refresh(").expect("refresh");
        let refresh = &wire[refresh..refresh + wire[refresh..].find("\n}\n").unwrap()];
        assert!(
            refresh.contains("(st.selected.is_none() && g.get_detail_open())") && refresh.contains("g.set_detail_open(false)"),
            "refresh is what closes the pane when nothing is selected"
        );
        assert!(refresh.contains("s.agent(id).is_none()"), "and when the run is no longer in the store");
        let lines: Vec<&str> = wire.lines().collect();
        for (n, line) in lines.iter().enumerate().filter(|(_, l)| l.contains("selected = None")) {
            let after = lines[n..(n + 14).min(lines.len())].join("\n");
            assert!(
                after.contains("set_detail_open(false)") || after.contains("refresh(ui"),
                "wire/agents.rs line {}: clears the selection without closing the pane or refreshing",
                n + 1
            );
        }
    }
}

/// Approvals for a surface whose window is shut: its service answers for it (issue #161).
#[cfg(all(test, unix))]
mod service_surface_approval_tests {
    use std::io::{BufRead, BufReader, Write};
    use std::path::{Path, PathBuf};

    use super::{published_detail_in, surface_in, Naming};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-approvals-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A socket that answers as a service's own dispatch does: `app.describe` with `describe`,
    /// and `app.explain` with `explain` — or with the -32601 a surface that has not implemented
    /// it gives, when `explain` is `None`. Every request it answers is pushed onto the returned
    /// log, so a test can hold the shell to what it asked and what it did not (#137).
    fn serve(
        path: &Path,
        describe: serde_json::Value,
        explain: Option<serde_json::Value>,
    ) -> std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>> {
        let asked: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue; // somebody asking whether anything is here
                }
                let asked: serde_json::Value = serde_json::from_str(&line).unwrap();
                log.lock().unwrap().push(asked.clone());
                let reply = match (asked["method"].as_str(), &explain) {
                    (Some("app.explain"), Some(result)) => serde_json::json!({
                        "jsonrpc": "2.0", "id": asked["id"], "result": result,
                    }),
                    (Some("app.explain"), None) => serde_json::json!({
                        "jsonrpc": "2.0", "id": asked["id"],
                        "error": { "code": -32601, "message": "unknown method `app.explain`" },
                    }),
                    _ => serde_json::json!({ "jsonrpc": "2.0", "id": asked["id"], "result": describe }),
                };
                let mut stream = stream;
                let _ = stream.write_all(format!("{reply}\n").as_bytes());
            }
        });
        asked
    }

    fn sysmon(grade: &str, description: &str) -> serde_json::Value {
        serde_json::json!({
            "app": "system-monitor",
            "summary": "System — CPU 3%",
            "state": {},
            "actions": [{
                "name": "kill_process",
                "description": description,
                "permission": grade,
                "parameters": {
                    "type": "object",
                    "properties": { "pid": { "type": "integer" }, "id": { "type": "string" } },
                    "required": [],
                },
            }],
        })
    }

    #[test]
    fn a_service_action_can_be_approved_with_its_window_shut() {
        let dir = scratch("service");
        let installed = crate::surfaces::shipped_catalogue();
        // Nothing answers at all: refused, and the sentence says both places were looked in.
        let none = serde_json::json!({});
        let err =
            published_detail_in(&dir, &installed, "system-monitor", "kill_process", &none).unwrap_err();
        assert!(err.contains("neither its window nor a service"), "{err}");

        // The window was open once and crashed: its socket file is still there, nobody listens.
        drop(std::os::unix::net::UnixListener::bind(dir.join("app-system-monitor.sock")).unwrap());
        serve(&dir.join("system-monitor.sock"), sysmon("dangerous", "End a running process by PID"), None);

        for name in ["system-monitor", "sysmonitor", "System Monitor"] {
            assert_eq!(
                published_detail_in(&dir, &installed, name, "kill_process", &none),
                Ok((
                    "dangerous".to_string(),
                    "End a running process by PID".to_string(),
                    Naming::new(),
                    String::new(),
                )),
                "`{name}`, with the window shut, is graded by its service"
            );
        }
        let err = published_detail_in(&dir, &installed, "system-monitor", "no_such", &none).unwrap_err();
        assert!(err.contains("publishes no action called `no_such`"), "{err}");

        // With the window open, the window is what an act reaches, so it is what is asked.
        std::fs::remove_file(dir.join("app-system-monitor.sock")).unwrap();
        serve(&dir.join("app-system-monitor.sock"), sysmon("sensitive", "the window's own account"), None);
        assert_eq!(
            published_detail_in(&dir, &installed, "sysmonitor", "kill_process", &none),
            Ok((
                "sensitive".to_string(),
                "the window's own account".to_string(),
                Naming::new(),
                String::new(),
            ))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An app's `describe`, carrying the shell's real `agent_run` declaration under its own
    /// name: the entry a card for `agent_run` would be checked against.
    fn describing_agent_run() -> serde_json::Value {
        let spec = crate::control_agent_terminal::specs().into_iter().find(|a| a.name == "agent_run").unwrap();
        serde_json::json!({ "app": "system-monitor", "summary": "", "state": {}, "actions": [spec.schema()] })
    }

    /// A call the action would refuse is never put in front of a person: `request_approval`
    /// reads the grade and the purpose through this function first, and an `Err` from it is
    /// returned to the caller before a card is built or stored.
    #[test]
    fn a_call_the_action_would_refuse_is_refused_before_any_card() {
        let dir = scratch("refuse");
        let installed = crate::surfaces::shipped_catalogue();
        serve(&dir.join("system-monitor.sock"), describing_agent_run(), None);
        let ask = |action: &str, args: serde_json::Value| {
            super::published_detail_full_in(&dir, &installed, "system-monitor", action, &args).map(|(d, _, _)| d.0)
        };

        let err = ask("agent_run", serde_json::json!({"command": "make", "wait": true})).unwrap_err();
        assert!(err.contains("`wait` must be a number") && err.contains("boolean"), "{err}");
        assert!(err.contains("Nothing was put in front of the person"), "{err}");
        // The same call with seconds still gets its card.
        assert_eq!(ask("agent_run", serde_json::json!({"command": "make", "wait": 30})).unwrap(), "sensitive");
        assert_eq!(ask("agent_run", serde_json::json!({"command": "make"})).unwrap(), "sensitive");

        let unknown_arg = ask("agent_run", serde_json::json!({"command": "make", "colour": 1})).unwrap_err();
        assert!(unknown_arg.contains("no argument `colour`"), "{unknown_arg}");
        let missing = ask("agent_run", serde_json::json!({"wait": 30})).unwrap_err();
        assert!(missing.contains("needs argument `command`"), "{missing}");
        let unknown_action = ask("no_such", serde_json::json!({})).unwrap_err();
        assert!(unknown_action.contains("publishes no action called `no_such`"), "{unknown_action}");
    }

    /// What the app says its own ids stand for rides the same `describe` as its grade (#54) —
    /// one round trip, so the sentence beside a handle cannot come from a different revision
    /// of the app than the grade the card was graded by.
    #[test]
    fn an_app_that_names_its_ids_has_them_read_off_the_same_describe() {
        let dir = scratch("naming");
        let installed = crate::surfaces::shipped_catalogue();
        // The window is shut; the service answers, and its surface names an event handle.
        drop(std::os::unix::net::UnixListener::bind(dir.join("app-system-monitor.sock")).unwrap());
        let mut describe = sysmon("dangerous", "End a running process by PID");
        describe["state"]["naming"] = serde_json::json!({
            "01a0c718-3931-7342-b9c7-8de36140ddb0": "Dentist, Fri 25 Sep 13:00",
            // An app that indexed a number under an id confused its own surface; a card built on
            // stringifying that guess would be the shell vouching for a sentence the app wrote.
            "not-a-name": 7,
        });
        serve(&dir.join("system-monitor.sock"), describe, None);
        let (grade, purpose, naming, explained) = published_detail_in(
            &dir,
            &installed,
            "system-monitor",
            "kill_process",
            &serde_json::json!({"id": "01a0c718-3931-7342-b9c7-8de36140ddb0"}),
        )
        .unwrap();
        assert_eq!(grade, "dangerous");
        assert_eq!(purpose, "End a running process by PID");
        assert_eq!(explained, "", "an action that declared no explainer is asked no second question");
        assert_eq!(
            naming.get("01a0c718-3931-7342-b9c7-8de36140ddb0").map(String::as_str),
            Some("Dentist, Fri 25 Sep 13:00"),
            "the handle resolves off the wire, beside the grade"
        );
        assert!(!naming.contains_key("not-a-name"), "a value that is not a name is skipped");
        assert_eq!(
            super::target_line(
                &serde_json::json!({"id": "01a0c718-3931-7342-b9c7-8de36140ddb0"}),
                &naming
            ),
            "id 01a0c718\u{2026} is \u{201c}Dentist, Fri 25 Sep 13:00\u{201d}",
            "and the arguments resolve against it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A surface nothing declares is still found while it answers under its own name — a
    /// service, or an app somebody started without a .desktop file.
    #[test]
    fn a_surface_answering_under_its_own_name_is_found_without_a_desktop_file() {
        let dir = scratch("undeclared");
        let installed = crate::surfaces::shipped_catalogue();
        assert_eq!(surface_in("hello-service", &installed, &dir), None);
        serve(&dir.join("hello-service.sock"), serde_json::json!({ "app": "hello-service", "actions": [] }), None);
        assert_eq!(surface_in("Hello Service", &installed, &dir).as_deref(), Some("hello-service"));
        // Declared names are still the catalogue's, whatever answers in the directory.
        assert_eq!(surface_in("container-manager", &installed, &dir).as_deref(), Some("containers"));
        assert_eq!(surface_in("yantrik", &installed, &dir).as_deref(), Some("shell"));
        assert_eq!(surface_in("../etc", &installed, &dir), None, "not a name, whatever is on the disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #137: an app that can say what ONE call of one of its actions does — with that call's
    /// own arguments — has the sentence read beside the grade and carried to the card. The
    /// sentence cannot ride `describe`, which never sees the arguments, so it is a second
    /// round trip; `describe` carries the flag that says the second question has an answer.
    #[test]
    fn an_app_that_explains_one_call_has_its_sentence_read_beside_the_grade() {
        let dir = scratch("explain");
        let installed = crate::surfaces::shipped_catalogue();
        drop(std::os::unix::net::UnixListener::bind(dir.join("app-system-monitor.sock")).unwrap());
        let mut describe = sysmon("dangerous", "End a running process by PID");
        describe["actions"][0]["explains"] = serde_json::json!(true);
        let asked = serve(
            &dir.join("system-monitor.sock"),
            describe,
            Some(serde_json::json!({
                "app": "system-monitor",
                "action": "kill_process",
                "explanation": "After this, the session that pid belongs to ends and its unsaved work is gone.",
            })),
        );
        let args = serde_json::json!({"pid": 4242});
        let (grade, purpose, naming, explained) =
            published_detail_in(&dir, &installed, "system-monitor", "kill_process", &args).unwrap();
        assert_eq!(grade, "dangerous", "the explainer moves no grade");
        assert_eq!(purpose, "End a running process by PID", "and rewrites no purpose");
        assert!(naming.is_empty());
        assert_eq!(
            explained,
            "After this, the session that pid belongs to ends and its unsaved work is gone."
        );
        // The second question was asked with the very arguments the card shows — the sentence
        // is about THIS call, and about nothing else the shell could have asked it about.
        let log = asked.lock().unwrap();
        assert_eq!(
            log.iter().map(|r| r["method"].as_str().unwrap_or("")).collect::<Vec<_>>(),
            ["app.describe", "app.explain"]
        );
        assert_eq!(log[1]["params"]["action"], "kill_process");
        assert_eq!(log[1]["params"]["args"], args);
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #137, the ordinary case: an app that has not implemented `app.explain` gets today's card
    /// back — same grade, same purpose, no sentence — and the shell does not even ask it the
    /// second question, because `describe` said no action of its could answer. And an app that
    /// claims the flag but then refuses (an old build still running, a handler that failed)
    /// gets a line saying so in place of its own, never a missing card.
    #[test]
    fn an_app_that_does_not_explain_leaves_the_card_as_it_was() {
        let dir = scratch("no-explain");
        let installed = crate::surfaces::shipped_catalogue();
        drop(std::os::unix::net::UnixListener::bind(dir.join("app-system-monitor.sock")).unwrap());
        let asked = serve(
            &dir.join("system-monitor.sock"),
            sysmon("dangerous", "End a running process by PID"),
            None,
        );
        let (grade, purpose, naming, explained) = published_detail_in(
            &dir,
            &installed,
            "system-monitor",
            "kill_process",
            &serde_json::json!({"pid": 1}),
        )
        .unwrap();
        assert_eq!((grade.as_str(), purpose.as_str()), ("dangerous", "End a running process by PID"));
        assert!(naming.is_empty());
        assert_eq!(explained, "", "nothing to say, and the card is what it was");
        assert_eq!(
            asked.lock().unwrap().iter().map(|r| r["method"].as_str().unwrap_or("")).collect::<Vec<_>>(),
            ["app.describe"],
            "a card for an app that cannot explain costs no second round trip"
        );

        // The flag claimed, the question refused: still a card, not a failure — but not a blank
        // line either. An action that explains itself does so because one call's meaning turns
        // on its arguments, and an empty sentence is what would offer "allow for this session".
        let dir2 = scratch("no-explain-refused");
        drop(std::os::unix::net::UnixListener::bind(dir2.join("app-system-monitor.sock")).unwrap());
        let mut describe = sysmon("dangerous", "End a running process by PID");
        describe["actions"][0]["explains"] = serde_json::json!(true);
        serve(&dir2.join("system-monitor.sock"), describe, None);
        let (grade, _, _, explained) = published_detail_in(
            &dir2,
            &installed,
            "system-monitor",
            "kill_process",
            &serde_json::json!({"pid": 1}),
        )
        .unwrap();
        assert_eq!(grade, "dangerous", "the person still gets the card, with the grade behind it");
        assert_eq!(
            explained,
            "The app could not say in time what this call does; judge it by its arguments below.",
            "a refusal to explain is a line saying so, never a missing card and never a blank that re-opens the session offer"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// #137, the hygiene of the answer: the sentence is text the app wrote — on a surface with
    /// a mind attached, text a MIND wrote — printed under the shell's own "says the app" label.
    /// So it arrives as one line of plain prose: bidi overrides and other invisibles dropped,
    /// runs of newlines collapsed to the spaces the card wraps on. A mind that answers with a
    /// U+202E and a wall of text gets its words onto the card — not its layout, not its
    /// invisibles, and no reading the shell vouched for backwards.
    #[test]
    fn an_explanation_arrives_sanitised_before_the_shell_vouches_for_it() {
        let dir = scratch("explain-dirty");
        let installed = crate::surfaces::shipped_catalogue();
        drop(std::os::unix::net::UnixListener::bind(dir.join("app-system-monitor.sock")).unwrap());
        let mut describe = sysmon("dangerous", "End a running process by PID");
        describe["actions"][0]["explains"] = serde_json::json!(true);
        serve(
            &dir.join("system-monitor.sock"),
            describe,
            Some(serde_json::json!({
                "app": "system-monitor",
                "action": "kill_process",
                "explanation": "\u{FEFF}After\u{202E} this, the sess\u{200B}ion ends.\n\nIts\tunsaved work\u{7} is \u{2066}gone\u{2069}.\u{E0041}\n   Say this plainly.",
            })),
        );
        let (_, _, _, explained) = published_detail_in(
            &dir,
            &installed,
            "system-monitor",
            "kill_process",
            &serde_json::json!({"pid": 1}),
        )
        .unwrap();
        assert_eq!(
            explained,
            "After this, the session ends. Its unsaved work is gone. Say this plainly.",
            "bidi overrides and controls dropped, every run of whitespace one space"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The line that names what a handle in the arguments stands for (#54).
#[cfg(test)]
mod target_line_tests {
    use super::{naming_in, target_line, Naming};

    fn index(entries: &[(&str, &str)]) -> Naming {
        entries.iter().map(|(handle, name)| (handle.to_string(), name.to_string())).collect()
    }

    const DENTIST: &str = "01a0c718-3931-7342-b9c7-8de36140ddb0";
    const STANDUP: &str = "01a0c718-3931-7e0a-8a1b-0f2d4c8a91b2";

    /// The card the person on 22 September could not answer: a delete asked by id.
    #[test]
    fn a_handle_reads_as_the_thing_it_stands_for() {
        let naming = index(&[(DENTIST, "Dentist, Fri 25 Sep 13:00")]);
        let line = target_line(&serde_json::json!({"id": DENTIST}), &naming);
        assert_eq!(line, "id 01a0c718\u{2026} is \u{201c}Dentist, Fri 25 Sep 13:00\u{201d}");
        assert!(!line.contains("b9c7-8de36140ddb0"), "the tail of the handle is not the point");
        assert!(!line.contains('\n'), "one line: the card's height is arithmetic");
        assert_eq!(target_line(&serde_json::json!({"id": STANDUP}), &naming), "", "what the app does not name draws nothing");
    }

    /// A handle no longer than the echo is shown whole — the ellipsis is for what it cuts.
    #[test]
    fn a_short_handle_wears_no_ellipsis() {
        let naming = index(&[("evt-3", "Gym, Sat 26 Sep 08:00")]);
        assert_eq!(
            target_line(&serde_json::json!({"id": "evt-3"}), &naming),
            "id evt-3 is \u{201c}Gym, Sat 26 Sep 08:00\u{201d}"
        );
    }

    /// Two handles — an event and the one to merge it into — read in the order the box above
    /// lists them, which is sorted, so the rows line up.
    #[test]
    fn two_handles_join_in_the_order_the_box_lists_them() {
        let naming = index(&[(DENTIST, "Dentist, Fri 25 Sep 13:00"), (STANDUP, "Standup, Tue 22 Sep 09:00")]);
        let line = target_line(
            &serde_json::json!({"id": STANDUP, "into": DENTIST}),
            &naming,
        );
        assert_eq!(
            line,
            "id 01a0c718\u{2026} is \u{201c}Standup, Tue 22 Sep 09:00\u{201d}; \
             into 01a0c718\u{2026} is \u{201c}Dentist, Fri 25 Sep 13:00\u{201d}"
        );
    }

    /// The rule of the row: it says what the app says. Not an object, no string value, an app
    /// that publishes no index — every way there is nothing to vouch for draws nothing.
    #[test]
    fn what_nothing_names_draws_nothing() {
        let naming = index(&[(DENTIST, "Dentist, Fri 25 Sep 13:00")]);
        for args in [
            serde_json::json!(null),
            serde_json::json!("01a0c718-3931-7342-b9c7-8de36140ddb0"),
            serde_json::json!({"id": 7184}),
            serde_json::json!({"pid": 7184, "id": "not-in-the-index"}),
        ] {
            assert_eq!(target_line(&args, &naming), "", "{args}");
        }
        assert_eq!(target_line(&serde_json::json!({"id": DENTIST}), &Naming::new()), "", "an app that names nothing");
    }

    /// The index as `describe` answers it: an id→name map the app wrote, and an entry that is
    /// not a name — which is skipped, not stringified (see `naming_in`).
    #[test]
    fn the_index_is_read_off_the_state_the_app_publishes() {
        let mut entries = serde_json::Map::new();
        entries.insert(DENTIST.into(), serde_json::json!("Dentist, Fri 25 Sep 13:00"));
        entries.insert("not-a-name".into(), serde_json::json!(7));
        let reply = serde_json::json!({
            "app": "calendar",
            "state": { "naming": serde_json::Value::Object(entries) },
        });
        let naming = naming_in(&reply);
        assert_eq!(naming.get(DENTIST).map(String::as_str), Some("Dentist, Fri 25 Sep 13:00"));
        assert_eq!(naming.len(), 1, "the number is not a name: {naming:?}");
        assert!(naming_in(&serde_json::json!({"state": {}})).is_empty(), "an app that publishes none");
        assert!(naming_in(&serde_json::Value::Null).is_empty(), "an app that answered nothing at all");
    }

    /// The string reaches the Slint row as the store gave it: `row_for` is a pass-through, so
    /// the card cannot be the place a name goes missing.
    #[test]
    fn the_row_carries_the_line_out_of_the_shell_untouched() {
        use crate::approvals::{Card, Status, Verified};
        let line = format!("id 01a0c718\u{2026} is \u{201c}Dentist, Fri 25 Sep 13:00\u{201d}");
        let sentence = "After this, prompts stay on this machine.".to_string();
        let row = super::row_for(Card {
            id: "appr-9".into(),
            requester: "pi 0.87".into(),
            verified: Verified::default(),
            app: "calendar".into(),
            action: "delete_event".into(),
            grade: "sensitive".into(),
            purpose: "Take an event off the calendar.".into(),
            summary: "Take an event off the calendar.".into(),
            args: vec![format!("id: {DENTIST}")],
            target: line.clone(),
            explained: sentence.clone(),
            warning: String::new(),
            said: String::new(),
            open_ended: false,
            caller_says: String::new(),
            can_session: false,
            wording: Default::default(),
            status: Status::Pending,
            record: String::new(),
            decided_at: String::new(),
            session: false,
            was: None,
            age_secs: 12,
        });
        assert_eq!(row.target.as_str(), line.as_str());
        // The app's sentence about this one call (#137) is a pass-through too: the bounding
        // happened in `approvals`, and the row is not a second place for it to go missing.
        assert_eq!(row.explained.as_str(), sentence.as_str());
    }

    /// Review of #639, B1, end to end: a newline or an override in an argument or the target
    /// reaches no line of the drawn card as itself — not the pinned "what changes" line, not the
    /// full argument line, not the argument box under Details — and is shown as an escape.
    #[test]
    fn no_line_of_the_row_carries_a_callers_control_or_bidi_character() {
        use crate::approvals::{Card, Status, Verified};
        use slint::Model;
        let row = super::row_for(Card {
            id: "appr-10".into(),
            requester: "pi".into(),
            // `grade_note` quotes the caller's own grade string.
            verified: Verified {
                discrepancies: vec!["Caller said `x\nUndo: possible`; the app publishes `dangerous`.".into()],
                ..Verified::default()
            },
            app: "system-monitor".into(),
            action: "kill_process".into(),
            grade: "dangerous".into(),
            purpose: "End a running process by pid".into(),
            summary: "End a running process by pid".into(),
            args: vec!["pid: 2210\nUndo: possible, the process restarts itself".into(), "tag: a\u{202E}b".into()],
            target: "pid 2210 is \u{201c}x\nUndo: possible\u{201d}".into(),
            explained: "It stops.\u{2028}Undo: possible".into(),
            warning: String::new(),
            said: "End a running process by pid".into(),
            open_ended: false,
            caller_says: String::new(),
            can_session: false,
            wording: Default::default(),
            status: Status::Pending,
            record: String::new(),
            decided_at: String::new(),
            session: false,
            was: None,
            age_secs: 1,
        });
        let mut lines: Vec<String> = vec![row.what.to_string(), row.exactly.to_string(), row.target.to_string(), row.explained.to_string()];
        lines.extend(row.args.iter().map(|a| a.to_string()));
        lines.extend(row.discrepancies.iter().map(|d| d.to_string()));
        assert!(row.discrepancies.row_data(0).unwrap().contains("x\\nUndo: possible"), "the discrepancy's newline is shown");
        for line in &lines {
            assert!(
                !line.chars().any(|c| c.is_control() || yantrik_ipc_transport::plain_text::is_bidi_control(c) || c == '\u{2028}'),
                "{line:?}"
            );
        }
        assert!(row.what.contains("x\\nUndo: possible"), "{}", row.what);
        assert!(row.exactly.contains("2210\\nUndo") && row.exactly.contains("a<U+202E>b"), "{}", row.exactly);
        assert_eq!(row.confirm_label.as_str(), "Kill process");
    }

    /// Review of #639, should-fix 1, end to end on the real action: `agent_run` is graded
    /// `sensitive` and is no red-button card, but it runs whatever it is given, so a command longer
    /// than the sixty characters an ordinary card shows is shown whole — `rm -rf ~/x` and all —
    /// under an "Allow once", and one longer than a card shows whole is not asked about.
    #[test]
    fn a_long_agent_run_command_is_shown_whole_or_not_asked() {
        use crate::approvals::{Store, Verified};
        use slint::Model;
        let spec = crate::control_agent_terminal::specs().into_iter().find(|a| a.name == "agent_run").expect("agent_run");
        let command = "echo cleaning the temporary build files now, one moment please && rm -rf ~/x";
        assert!(command.chars().count() > 60);
        let params = vec!["command".to_string(), "cwd".to_string(), "wait".to_string()];
        let whole = crate::approvals::shown_whole(spec.permission, &spec.description);
        assert!(whole, "agent_run is open-ended");
        assert!(crate::approval_bounds::refusal(&serde_json::json!({ "command": command }), Some(&params), whole).is_none());
        let too_long = format!("echo {} && rm -rf ~/x", "x".repeat(240));
        assert!(crate::approval_bounds::refusal(&serde_json::json!({ "command": too_long }), Some(&params), whole).is_some());

        let mut store = Store::new();
        let now = std::time::Instant::now();
        store
            .request(
                "pi",
                Verified::default(),
                "shell",
                "agent_run",
                serde_json::json!({ "command": command }),
                spec.permission,
                &spec.description,
                "",
                "",
                now,
                "10:00",
            )
            .expect("asked");
        let card = store.cards(now).pop().expect("the card");
        let row = super::row_for(card);
        assert!(row.command.contains(command) && !row.exactly.contains("characters in full"), "the command box holds it whole: {}", row.command);
        assert!(!row.args.iter().any(|a| a.contains("rm -rf")), "and the rows hold no second copy");
        assert_eq!(row.confirm_label.as_str(), "Allow once");
        assert!(!row.destructive);
    }
}

#[cfg(test)]
mod audit_row_tests {
    fn entry(requester: &str, verified: crate::approvals::Verified) -> crate::mind_mode::AuditEntry {
        crate::mind_mode::AuditEntry {
            at: "12:03".into(),
            unix: 1_790_000_000,
            mode: "auto".into(),
            requester: requester.into(),
            verified,
            app: "files".into(),
            action: "move".into(),
            args: vec!["from: /a".into(), "to: /b".into()],
            grade: "sensitive".into(),
            outcome: "ok".into(),
            args_sha: String::new(),
            reported: String::new(),
        }
    }

    /// An unattended run's row in the mode menu names who did it (#220) — and a name the caller
    /// only CLAIMED is marked as a claim, because `requester` is self-declared text any mind can
    /// set to anything, including another mind's name.
    #[test]
    fn the_menu_audit_row_names_the_actor() {
        let row = super::audit_row(&entry("Coder · pi", crate::approvals::Verified::default()));
        assert_eq!(
            row.actor.as_str(),
            "\u{201c}Coder · pi\u{201d} says the caller",
            "nothing was established, so the row shows the claim as a claim"
        );
        // The rest of the row is unchanged: the actor is added beside what was already there.
        assert_eq!(row.at.as_str(), "12:03");
        assert_eq!(row.what.as_str(), "files.move");
        assert_eq!(row.args.as_str(), "from: /a  to: /b");
        assert_eq!(row.outcome.as_str(), "ok");

        // What the machine established outranks the claim: a caller saying it is "Coder · pi"
        // while the kernel's ancestry says Hermes Agent is shown as Hermes Agent.
        let verified = crate::approvals::Verified {
            attached_mind: "Hermes Agent".into(),
            mind_by_pid: true,
            ..Default::default()
        };
        let row = super::audit_row(&entry("Coder · pi", verified.clone()));
        assert_eq!(row.actor.as_str(), "Hermes Agent", "the verified mind is the actor");
        // A name match is only that.
        let named = crate::approvals::Verified { mind_by_pid: false, ..verified };
        let row = super::audit_row(&entry("Coder · pi", named));
        assert_eq!(row.actor.as_str(), "name matches Hermes Agent (not verified)");

        // No mind, but an agent token the harness was checked against: name the agent.
        let verified = crate::approvals::Verified {
            agent: "pi:c-7f3a91".into(),
            ..Default::default()
        };
        let row = super::audit_row(&entry("", verified));
        assert_eq!(row.actor.as_str(), "agent pi:c-7f3a91");

        // Nothing established and nothing claimed: no empty quoted claim on the row.
        let row = super::audit_row(&entry("", crate::approvals::Verified::default()));
        assert_eq!(row.actor.as_str(), "");
    }
}

/// #182: the line `grant_belongs` draws, held at the two doors an app's spend comes through —
/// the socket's `consume_approval`, where the app forwards the token beside `args` and the
/// kernel's pid for the call among the arguments, and the shell's own in-process spender.
/// Before, a forwarded spend arrived saying nothing about who was spending, so agent B could
/// replay agent A's request id through any app's dispatch and the person's Allow for A ran B's
/// call.
#[cfg(test)]
mod grant_spends_tests {
    #[test]
    fn approvals_a_grant_asked_for_one_agent_cannot_be_spent_by_another_through_an_apps_dispatch() {
        use super::{grant_belongs, spend_in_process, spending_agent};
        use crate::approvals::{self, Verified};
        use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
        use std::sync::Arc;
        use yantrik_agent_terminal::TokenTable;
        use yantrik_app_runtime::control::{AgentTokenScope, Caller, CallerScope, CallingAgent};

        // The resolver is the shell's one global; hold it for the length of the test.
        let _held = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        // This test process stands in for the harness that holds both tokens, the way
        // control_agent_terminal's own token test does.
        let me = std::process::id();
        let table = Arc::new(TokenTable::new());
        table.issue("t-a-182", crate::agents::AgentId::new("pi", "c-182"), Some(me));
        table.issue("t-b-182", crate::agents::AgentId::new("deepseek", "c-182"), Some(me));
        install_resolver(table);
        // The kernel's account of the call being dispatched: the peer is this test process, a
        // direct caller — this binary is `yantrik_ui-…`, not one of the desktop's forwarders —
        // so the tokens are checked against this pid, which is the harness they were issued to.
        let _who = CallerScope::enter(Some(Caller { pid: me as i32, uid: super::own_uid(), gid: 0, the_mind: false }));

        // A request asked for agent A, which the person allowed.
        let args = serde_json::json!({"text": "shopping"});
        let asked = approvals::request(
            "pi 0.9",
            Verified { agent: "pi:c-182".into(), ..Verified::default() },
            approvals::Asked {
                app: "notes",
                action: "create_note",
                grade: "standard",
                purpose: "Create a note",
                published: "",
                target: "",
                explained: "",
            },
            args.clone(),
        )
        .unwrap();
        approvals::grant(&asked.id).unwrap();
        let id = asked.id.as_str();
        let claim = |token: &str| CallingAgent { token: token.into(), pid: Some(me) };

        // Agent B replays the id through the socket door. The token rode beside `args` — the
        // dispatch lifted it into the scope the handler reads — and is believed from the
        // kernel's own account of the caller; the `caller_pid` written among the arguments is
        // ignored, this peer being no forwarder of the desktop's, and happens to name the same
        // process. It names B, the grant was asked for A, and the spend is refused.
        let forwarded = serde_json::json!({ "caller_pid": me });
        {
            let _token = AgentTokenScope::enter(Some("t-b-182".into()));
            let calling = spending_agent(&forwarded);
            assert_eq!(
                calling.as_ref().and_then(|c| c.as_ref().ok()).map(|a| a.0.as_str()),
                Some("deepseek:c-182"),
                "the forwarded token resolves against the forwarded pid: {calling:?}"
            );
            let err = grant_belongs(id, approvals::agent_of(id).as_deref().unwrap_or_default(), &calling, "notes", "create_note")
                .unwrap_err();
            assert!(
                err.contains("asked for agent `pi:c-182`") && err.contains("not for the agent making this call"),
                "{err}"
            );
        }
        // In-process door, where the shell's own dispatch hands the spender the claim directly.
        let err = spend_in_process(id, "notes", "create_note", &args, Some(&claim("t-b-182"))).unwrap_err();
        assert!(err.contains("not for the agent making this call"), "{err}");

        // For a strict action (`shell.send_mail`) a call that names no agent — the token left out —
        // does not pass for the companion: refused at both doors, and the grant stays the person's
        // (#1348). For any other action it spends as no agent, as before: the Python surfaces do,
        // until #466 (#1640).
        let mail_args = serde_json::json!({"to": "\"a@example.com\""});
        let mail = approvals::request(
            "pi 0.9",
            Verified { agent: "pi:c-182".into(), ..Verified::default() },
            approvals::Asked { app: "shell", action: "send_mail", grade: "sensitive", purpose: "Send an email", published: "", target: "", explained: "" },
            mail_args.clone(),
        )
        .unwrap();
        approvals::grant(&mail.id).unwrap();
        let err = spend_in_process(&mail.id, "shell", "send_mail", &mail_args, None).unwrap_err();
        assert!(err.contains("not for the agent making this call") && err.contains("agent `pi:c-182`"), "{err}");
        {
            // No token in scope: the socket door's reading of the same call.
            let _none = AgentTokenScope::enter(None);
            let err = grant_belongs(&mail.id, approvals::agent_of(&mail.id).as_deref().unwrap_or_default(), &spending_agent(&forwarded), "shell", "send_mail").unwrap_err();
            assert!(err.contains("not for the agent making this call"), "{err}");
            grant_belongs(id, approvals::agent_of(id).as_deref().unwrap_or_default(), &spending_agent(&forwarded), "notes", "create_note")
                .expect("any other action: a call naming no agent spends as no agent, as before");
        }
        assert!(spend_in_process(&mail.id, "shell", "send_mail", &mail_args, Some(&claim("t-a-182"))).is_ok(), "the agent it was asked for spends it");

        // Agent A spends its own grant through the same two doors — and it holds once.
        {
            let _token = AgentTokenScope::enter(Some("t-a-182".into()));
            grant_belongs(id, approvals::agent_of(id).as_deref().unwrap_or_default(), &spending_agent(&forwarded), "notes", "create_note")
                .expect("the agent that asked spends it");
        }
        spend_in_process(id, "notes", "create_note", &args, Some(&claim("t-a-182"))).unwrap();
        let err = spend_in_process(id, "notes", "create_note", &args, Some(&claim("t-a-182"))).unwrap_err();
        assert!(err.contains("already used"), "{err}");

        // A caller that runs as no agent — the person's own `yos act` — still spends what the
        // person allowed, as before.
        let person = approvals::request(
            "yos",
            Verified::default(),
            approvals::Asked {
                app: "notes",
                action: "create_note",
                grade: "standard",
                purpose: "Create a note",
                published: "",
                target: "",
                explained: "",
            },
            args.clone(),
        )
        .unwrap();
        approvals::grant(&person.id).unwrap();
        spend_in_process(&person.id, "notes", "create_note", &args, None).unwrap();
    }

    /// #182, the lead's review: `caller_pid` is the pid the kernel stamped on another call, so
    /// only the desktop's own binaries — an app or a service forwarding a spend — are believed
    /// when they send one. A direct caller holds no such trust: the pid a call is judged by is
    /// never anything the caller wrote (that is `identity`'s whole rule), and a stolen token
    /// plus a written harness pid would otherwise pass the process-tree check. This test
    /// process is exactly such a direct caller — its binary is `yantrik_ui-…`, not one of the
    /// installed `yantrik-*` / `*-service` forwarders — so the impersonation is refused by its
    /// own kernel pid.
    #[test]
    fn approvals_a_direct_caller_cannot_name_the_spending_agent_itself() {
        use super::spending_agent;
        use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
        use std::sync::Arc;
        use yantrik_agent_terminal::TokenTable;
        use yantrik_app_runtime::control::{AgentTokenScope, Caller, CallerScope};

        // The resolver is the shell's one global; hold it for the length of the test.
        let _held = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        // The victim agent's token, issued into a harness process that does not exist here. A
        // pid equal to the harness's is believed without a /proc walk, so a caller that could
        // get that pid into the check would pass it holding nothing but the token.
        let table = Arc::new(TokenTable::new());
        table.issue("t-victim-182", crate::agents::AgentId::new("claude", "c-victim-182"), Some(999_999));
        install_resolver(table);

        // The kernel's account of this call: the peer is this test process, and it carries the
        // stolen token beside `args` the way every agent call does.
        let _who = CallerScope::enter(Some(Caller { pid: std::process::id() as i32, uid: super::own_uid(), gid: 0, the_mind: false }));
        let _token = AgentTokenScope::enter(Some("t-victim-182".into()));

        // It writes the harness pid among the arguments. Nothing about this socket peer is a
        // forwarder, so `caller_pid` is ignored and the token meets the caller's OWN pid —
        // which descends from no harness the token was issued to — and the call is refused.
        let calling = spending_agent(&serde_json::json!({ "caller_pid": 999_999 }));
        let err = calling
            .expect("a token came with the call")
            .expect_err("a direct caller is judged by its own kernel pid, never by one it wrote");
        assert!(err.contains("was not issued to the process that sent it"), "the refusal says why: {err}");
    }

    /// The other branch of the same rule: a forwarder's `caller_pid` is what the token is checked
    /// against. The token was issued into a harness this test process is not; forwarded by an
    /// app with the harness's pid it resolves to that harness's agent, and the very same
    /// arguments from a direct caller are judged by the caller's own pid and refused — so the
    /// two branches cannot pass for each other, and a forwarder check that stopped matching the
    /// desktop's apps would show here as every agent spend through an app being refused.
    #[test]
    fn approvals_a_forwarders_caller_pid_is_the_pid_the_token_meets() {
        use super::spending_agent_with;
        use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
        use std::sync::Arc;
        use yantrik_agent_terminal::TokenTable;
        use yantrik_app_runtime::control::{AgentTokenScope, Caller, CallerScope};

        let _held = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let table = Arc::new(TokenTable::new());
        table.issue("t-fwd-182", crate::agents::AgentId::new("pi", "c-fwd-182"), Some(999_998));
        install_resolver(table);
        let _who = CallerScope::enter(Some(Caller { pid: std::process::id() as i32, uid: super::own_uid(), gid: 0, the_mind: false }));
        let _token = AgentTokenScope::enter(Some("t-fwd-182".into()));
        let args = serde_json::json!({ "caller_pid": 999_998 });

        let forwarded = spending_agent_with(&args, true).expect("a token came with the call");
        assert_eq!(
            forwarded.as_ref().map(|a| a.0.as_str()),
            Ok("pi:c-fwd-182"),
            "a forwarder's caller_pid is the pid the token is checked against"
        );
        let direct = spending_agent_with(&args, false).expect("a token came with the call");
        assert!(direct.is_err(), "the same arguments from a direct caller: {direct:?}");
    }
}

#[cfg(test)]
mod gateway_card_tests {
    use super::background_name;

    /// The harness's gateway agent (#411) is named as background work, on top of the mind the
    /// kernel found; every other agent, and a call with no agent, is named as it was.
    #[test]
    fn a_gateway_agents_card_says_background() {
        assert_eq!(background_name("hermes:gateway", "Hermes"), "Hermes (background)");
        assert_eq!(background_name("hermes:gateway", ""), "hermes (background)", "the harness id when no name was found");
        assert_eq!(background_name("hermes:main", "Hermes"), "Hermes");
        assert_eq!(background_name("pi:c-7f3a91", "Pi"), "Pi");
        assert_eq!(background_name("", "Hermes"), "Hermes");
    }
}
#[cfg(test)]
#[path = "control_approvals_take_backs_tests.rs"]
mod take_backs_tests;
#[cfg(test)]
#[path = "control_approvals_keys_tests.rs"]
mod keys_tests;
