//! `taint_scope` and `taint_mark`: which of the person's conversations a bridge's private reads
//! count against, for `yos-mcp` (see `taint_scope`).
//!
//! Both are `safe` and neither takes anything that names a conversation: the caller's
//! conversation is what the desktop can establish about the caller, never what the caller says.
//!
//! **Only a call the desktop can attribute to the Lens conversation follows the Lens scope.**
//! Every other caller answers `follows: false`, and its bridge keeps its own taint for as long as
//! it runs, as the process scope always did. A caller the desktop cannot attribute is never
//! guessed into the Lens's conversation: it keeps its taint (fail closed).
//!
//! - A believed agent token for `<harness>:main` — the person's chat with that mind — follows that
//!   harness's scope. The token is issued for that one conversation and the bridge that carries it
//!   serves that conversation alone, so its calls are the Lens conversation's.
//! - Any other agent (a sub-agent, a role, a recipe) answers `follows: false`: the person's + does
//!   not start that mind's conversation again. A token that is not believed is refused.
//! - **No token** (Hermes and OpenClaw start their bridge with none) answers `follows: false`.
//!   One such bridge is the gateway's, and serves every session the gateway runs: the Lens, and
//!   also its cron jobs, its background (`/bg`) tasks and any other platform it is on. Nothing the
//!   desktop holds says which of those a call came from. The process walk names the mind, not
//!   the session. An open Lens turn says when the Lens is working, not that this call is its
//!   own: a cron job can call in the same second. Following the Lens scope there would let the
//!   person's + clear a background session that had read private state (security review of #817,
//!   design point 1). So a tokenless bridge keeps its taint until it ends, as it did before.
//!
//! A refusal is what the bridge reads as "the same scope": nothing it holds is cleared.
//!
//! `taint_mark` only adds. Nothing on this surface begins a scope or takes a read away: that is
//! the person's + in the Lens (`wire::chat`), and a test in `taint_scope` reads the source to keep
//! it so.

use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

use crate::agents::AgentId;
use crate::taint_scope::{self, Scope};

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface
        .action(
            Action::new(
                "taint_scope",
                "Which of the person's conversations the caller is in, for the taint rule: its id, whether the person began it with + in the Lens, and the private reads made in it. Only the person's + begins one",
            )
            .risk("safe"),
            move |_args| {
                Ok(match callers_conversation()? {
                    Caller::Lens(harness) => answer(&harness, &taint_scope::current(&harness)),
                    Caller::Own(why) => own(why, None, None, None),
                })
            },
        )
        .action(
            Action::new(
                "taint_mark",
                "Record that the caller's conversation has read private state. It only ever adds; nothing here clears a conversation's reads",
            )
            .risk("safe")
            .arg(Param::text("read").describe("What was read, by the tool's name: os_describe, shell.read_screen"))
            .arg(Param::text("outside").optional().describe("The same name, when what was read is also text from outside (a page, a mail, a screen, a command's output): a list of its own, beside `read`, that only adds"))
            .arg(Param::text("app").optional().describe("For a describe: the app that was described. Only the voice reads it (what it keeps quiet), and only after the shell has resolved it to an app it knows"))
            .arg(Param::text("command").optional().describe("For a command's output: `plain` when it was a plain command, anything else for every other kind. Only the voice reads it")),
            move |args| {
                let text = |key: &str| args.get(key).and_then(|v| v.as_str());
                crate::phone::lock::only_of_memory(crate::picker::choose::locked(), text("read").unwrap_or_default())?;
                mark_read_of(args["read"].as_str(), text("outside"), text("app"), text("command"))
            },
        )
}

fn answer(harness: &str, scope: &Scope) -> serde_json::Value {
    serde_json::json!({
        "follows": true,
        "harness": harness,
        "scope": scope.id,
        "begun": scope.begun.as_str(),
        "read": scope.read,
        "outside": scope.outside,
        // The names in the voice's own account. A mark that is only for the voice is in no other list, and a mind that marks gives a
        // result out only when the answer shows that the mark is held.
        "voice": crate::voice_marks::records(scope).into_iter().map(|h| h.name).collect::<Vec<_>>(),
        "conversation_allowed": crate::conversation_allow::caller_allowed(),
        // For a note the Mind makes now (#2209): might an answer of this chat be spoken at this moment.
        "voice_now": crate::voice_marks::voice_now(harness, scope),
    })
}

/// Also called directly by actions which return private contents, while the caller is in scope.
/// `outside` is the same name when what was read is also text from outside (#2049): it is added beside `read`, never instead of it.
pub(crate) fn mark_read(read: Option<&str>, outside: Option<&str>) -> Result<serde_json::Value, String> {
    mark_read_of(read, outside, None, None)
}

/// The same, for a read of an app that was described (`app`) or of a command (`command`), both only for the voice: they decide how long the answers
/// stay on the screen.
fn mark_read_of(read: Option<&str>, outside: Option<&str>, app: Option<&str>, command: Option<&str>) -> Result<serde_json::Value, String> {
    Ok(match callers_conversation()? {
        Caller::Lens(harness) => {
            if let Some(what) = outside {
                crate::conversation_allow::fold_turns(&harness);
                taint_scope::mark_outside(&harness, what);
            }
            let what = read.unwrap_or_default();
            // The kind of the read is decided now, by what the shell knows at this moment, and kept with the mark (#2179).
            answer(&harness, &taint_scope::mark_as(&harness, what, crate::voice_kind::when_read(what, app, command)))
        }
        Caller::Own(why) => own(why, read, outside, app),
    })
}

/// The answer for a caller the Lens's + does not start again. An agent of its own (a sub-agent, a role) also hears the marks a
/// hand-over gave it (`inherited`) and the shell keeps its own marks, to hand back with its answer (`seat`, #2049). A gateway's
/// turn keeps `outside` with its reads, so its answer says it as the Lens's does.
fn own(why: &'static str, read: Option<&str>, outside: Option<&str>, app: Option<&str>) -> serde_json::Value {
    let calling = crate::control_agent_terminal::calling_agent().and_then(Result::ok);
    let gateway = calling.as_ref().is_some_and(|a| a.conversation() == AgentId::GATEWAY);
    // Hermes as a helper: its one bridge calls as `<harness>:gateway` in the turn of whichever helper it answers, so what is held for
    // the helpers at work is told to it, and what it marks comes back to them (the shell cannot say which: all of them together).
    let turn = calling.as_ref().filter(|_| gateway).map(|a| (crate::seat::Seat::of_agent(a), crate::seat::open_helpers(a.harness())));
    let agent = calling.filter(|a| a.conversation() != AgentId::MAIN && a.conversation() != AgentId::GATEWAY);
    if let Some(agent) = &agent {
        let kind = crate::voice_kind::of_an_agent(read.or(outside).unwrap_or_default(), app);
        crate::seat::note_own(agent, read, outside, kind);
    }
    if let Some(what) = outside.filter(|_| gateway) {
        crate::conversation_allow::outside_of_caller().mark(what);
    }
    if let Some((turn, helpers)) = &turn {
        crate::seat::take_from_helpers(turn, helpers);
    }
    let mut answer = crate::conversation_allow::own_answer(why, read);
    if let Some((turn, helpers)) = &turn {
        crate::seat::give_to_helpers(turn, helpers);
    }
    if let (Some(agent), Some(object)) = (&agent, answer.as_object_mut()) {
        object.insert("inherited".into(), crate::seat::inherited(agent));
    }
    answer
}

/// Which conversation a caller's private reads count against.
#[derive(Debug, PartialEq, Eq)]
enum Caller {
    /// The Lens conversation with this harness: the person's + starts it again.
    Lens(String),
    /// Its own, kept for as long as its bridge runs. Why, in the person's words.
    Own(&'static str),
}

/// Another agent's own conversation: the person's + in the Lens is not about it.
const AN_AGENTS_OWN: &str = "This agent's conversation is its own, not one the person starts again with + in the Lens, so its taint lasts as long as its session.";

/// A bridge with no token: one process serving every session of its gateway.
const A_SHARED_BRIDGE: &str = "This bridge carries no agent token, so the desktop cannot tell which of the mind's sessions a call comes from: the Lens conversation, a scheduled job, a background task or another chat. The person's + in the Lens does not clear it, so its taint lasts as long as the bridge runs.";

/// Has the shell's own record of the caller's conversation got a private read in it? Only for a
/// caller the shell follows (a believed `<harness>:main` token); any other caller, a tokenless
/// bridge included, is one it cannot place, so this is false and the bridge's flag is all there is.
pub(crate) fn caller_has_read_private() -> bool {
    match callers_conversation() {
        Ok(Caller::Lens(harness)) => !taint_scope::current(&harness).read.is_empty(),
        _ => {
            helpers_read_in();
            crate::conversation_allow::caller_turn_has_read_private()
        }
    }
}

/// A gateway's call in a turn of its own may be a helper's: what is held for the helpers at work counts in that turn before it is asked
/// about (#2049). Any other caller is left as it is.
fn helpers_read_in() {
    if let Some(Ok(agent)) = crate::control_agent_terminal::calling_agent().filter(|c| c.as_ref().is_ok_and(|a| a.conversation() == AgentId::GATEWAY)) {
        crate::seat::take_from_helpers(&crate::seat::Seat::of_agent(&agent), &crate::seat::open_helpers(agent.harness()));
    }
}

/// For a correction (#2031, condition 5): has the caller's conversation read anything private besides what the thing's own app
/// left (`make_list::OWN_APP`), or taken in text from outside (`Scope::outside`, #2049)? The marks stay in the scope; only here are
/// those of the thing's own app not counted. A caller the shell does not follow as the Lens keeps the whole rule of
/// [`caller_has_read_private`], and asks for outside text by its own record.
pub(crate) fn caller_has_read_beyond_own() -> bool {
    match callers_conversation() {
        Ok(Caller::Lens(harness)) => {
            let scope = taint_scope::current(&harness);
            yantrik_ipc_transport::make_list::correction_is_steered(&scope.read, &scope.outside)
        }
        _ => {
            helpers_read_in();
            crate::conversation_allow::caller_turn_has_read_private() || crate::conversation_allow::caller_has_outside_text()
        }
    }
}

/// The taint scope of the caller's chat now: only for a believed `<harness>:main` token, the person's chat with that mind. `None`
/// for any other caller, and then nothing is "made in this chat" (#2031).
pub(crate) fn callers_scope_id() -> Option<String> {
    match callers_conversation() {
        Ok(Caller::Lens(harness)) => Some(taint_scope::current(&harness).id),
        _ => None,
    }
}

/// The taint scope the chat of `maker` (as an app records a maker: `agent <mind>:<conversation>`) is in now, for a make the app has just
/// told the shell about (#2031). Only the person's chat with the mind (`<mind>:main`) has one, and only while a turn the person opened
/// is still open for it (`make_list::scope_to_record`); any other maker, and any other time, has none.
pub(crate) fn scope_of_maker(maker: &str) -> Option<String> {
    match yantrik_ipc_transport::identity::Identity::parse(maker) {
        yantrik_ipc_transport::identity::Identity::Agent(id) => {
            let agent = AgentId(id);
            if agent.conversation() != AgentId::MAIN {
                return None;
            }
            yantrik_ipc_transport::make_list::scope_to_record(crate::turn_now::persons_turn_open_for(&agent.0), || Some(taint_scope::current(agent.harness()).id))
        }
        yantrik_ipc_transport::identity::Identity::Program(_) => None,
    }
}

/// Where each thing an agent made was made, by its taint scope, kept beside the scopes (`own_chats.json`).
fn made_in_chats() -> std::sync::MutexGuard<'static, yantrik_ipc_transport::own_chats::OwnChats> {
    static CHATS: std::sync::OnceLock<std::sync::Mutex<yantrik_ipc_transport::own_chats::OwnChats>> = std::sync::OnceLock::new();
    CHATS.get_or_init(|| std::sync::Mutex::new(yantrik_ipc_transport::own_chats::OwnChats::kept_in(taint_scope::beside("own-chats.json")))).lock().unwrap_or_else(|e| e.into_inner())
}

/// The make of `id` was recorded (the receipt) while its maker's chat was in `scope`.
pub(crate) fn remember_made(id: &str, scope: &str) {
    made_in_chats().remember(id, scope);
}

/// The scope `id` was made in, if the shell recorded it.
pub(crate) fn made_in(id: &str) -> Option<String> {
    made_in_chats().scope_of(id).map(str::to_string)
}

/// The caller's conversation, from what the desktop itself can establish; an error when a token
/// is presented and not believed.
fn callers_conversation() -> Result<Caller, String> {
    match crate::control_agent_terminal::calling_agent() {
        Some(Ok(agent)) => Ok(attributed(Some(&agent))),
        Some(Err(why)) => Err(format!("the taint scope cannot be read for this caller: {why}")),
        None => Ok(attributed(None)),
    }
}

/// The rule, apart from how the token is read. Only `<harness>:main`, by a believed token, is the
/// Lens conversation. Any other agent, and any caller with no token, keeps its own.
fn attributed(agent: Option<&AgentId>) -> Caller {
    match agent {
        Some(agent) if agent.conversation() == AgentId::MAIN => Caller::Lens(agent.harness().to_string()),
        Some(_) => Caller::Own(AN_AGENTS_OWN),
        None => Caller::Own(A_SHARED_BRIDGE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mind withholds what it recalled until the answer shows its mark (`desktop_mark`, harnesses/mind/mind_memory.py). The second
    /// mark of a recall is in the voice's account and in no other list: without it in the answer no such recall was ever given.
    #[test]
    fn the_answer_shows_the_mark_that_is_only_for_the_voice() {
        let mut scopes = crate::taint_scope::Scopes::in_memory(|| "5".repeat(32));
        scopes.begin_by_person("taint-answer");
        scopes.mark("taint-answer", "memory_recall");
        let said = answer("taint-answer", &scopes.mark("taint-answer", yantrik_aloud::marks::MEMORY_NOT_PLAIN));
        assert_eq!(said["read"], serde_json::json!(["memory_recall"]), "cards and commands decide by `read`, which the voice does not touch");
        assert_eq!(said["voice"], serde_json::json!(["memory_recall_not_plain"]));
        assert_eq!(said["follows"], true);
    }

    /// The person's chat with a mind, by its own token, follows the Lens; an agent the person's +
    /// does not start again keeps its own.
    #[test]
    fn only_a_main_conversation_follows_the_lens() {
        assert_eq!(attributed(Some(&AgentId::new("pi", AgentId::MAIN))), Caller::Lens("pi".to_string()));
        assert_eq!(attributed(Some(&AgentId::new("pi", "c-7f3a91"))), Caller::Own(AN_AGENTS_OWN));
        assert_eq!(attributed(Some(&AgentId::new("deepseek", "c-role1"))), Caller::Own(AN_AGENTS_OWN));
        // The harness's gateway token (#411): its background work is never the person's chat, so
        // the Lens's + does not clear its taint.
        assert_eq!(attributed(Some(&AgentId::new("hermes", AgentId::GATEWAY))), Caller::Own(AN_AGENTS_OWN));
    }

    /// #2031: a make is recorded with the scope of the person's chat with its maker, and with no other: a sub-agent, a gateway, a
    /// program and a maker spelled any other way have none, so what they made is never corrected unasked.
    #[test]
    fn only_the_persons_chat_with_a_mind_is_a_scope_a_make_is_recorded_in() {
        for maker in ["agent pi:c-7f3a91", "agent hermes:gateway", "agent deepseek:c-role1", "forge.py", "", "agent pi", "pi:main", "agent pi:main x"] {
            assert_eq!(scope_of_maker(maker), None, "{maker:?}");
        }
        // The person's own chat, with no turn of the person's open for that mind: nothing is recorded either.
        assert_eq!(scope_of_maker("agent no-turn-is-open-here:main"), None);
    }

    /// A caller with no token is a gateway's bridge, shared by the Lens and the gateway's cron
    /// jobs, background tasks and other chats. The desktop cannot say which of them is calling,
    /// so it never follows the Lens: the person's + does not clear it (fail closed).
    #[test]
    fn a_caller_with_no_token_keeps_its_own_taint() {
        assert_eq!(attributed(None), Caller::Own(A_SHARED_BRIDGE));
        assert!(A_SHARED_BRIDGE.contains("does not clear it"), "the answer tells the truth about +");
    }

    /// Neither action takes anything that names a conversation, and neither is graded above `safe`.
    /// Attribution reads no process walk and no turn: only the token says a call is the Lens's.
    #[test]
    fn neither_action_takes_a_conversation_from_the_caller() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_taint_scope.rs");
        let whole = std::fs::read_to_string(path).unwrap();
        let code = whole.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("Param::").count(), 4, "taint_mark takes `read`, `outside`, `app` and `command`, and nothing that names a conversation");
        for name in ["\"harness\")", "\"scope\")", "\"agent\")", "\"conversation\")"] {
            assert!(!code.contains(&format!("Param::text({name}")), "no action takes {name}");
        }
        assert_eq!(code.matches(".risk(\"safe\")").count(), 2);
        assert!(!code.contains("begin_by_person"), "nothing on the surface begins a scope");
        // One rule makes a caller the Lens's; the two actions and the approval's taint check read it, and so do the two readers a
        // correction needs (#2031): the taint besides its own marks, and the scope of the chat it is in.
        assert_eq!(code.matches("Caller::Lens(").count(), 6, "one rule, five readers");
        assert!(code.contains("Ok(Caller::Lens(harness)) => !taint_scope::current(&harness).read.is_empty()"), "the approval check only reads the record");
        assert!(code.contains("fn caller_has_read_private"), "named, so a fifth reader is a decision");
        assert!(!code.contains("caller_identity::resolve"), "a process walk names the mind, not the session");
    }
}
