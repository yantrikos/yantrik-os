//! The wire between a harness and this OS.
//!
//! Eight methods, spoken by the harness to the `harness` socket. That is the whole interface, and
//! its smallness is the point: a harness already knows how to be itself — `yantrik-mind` has its
//! own models and config, hermes-agent has its own — and none of that is the OS's business. The
//! OS offers somewhere to attach and a way to be handed turns.
//!
//! # Why the harness dials in, and polls
//!
//! The socket bus here is request/response: a server answers calls, it does not push. Rather than
//! bend that, the harness asks for work — [`POLL`] answers with a turn if one is waiting and with
//! `{}` if none is, and the harness asks again. Three things fall out of it, all of them wanted:
//!
//! - **Anything with a JSON-RPC client can be a harness.** No callback URL to configure, no port
//!   to open, no inbound reachability. A harness behind NAT or in a container works the same as
//!   one on this machine.
//! - **The OS never has to know where a harness lives.** It has no endpoint, no key, no model
//!   name — the harness brought its own.
//! - **Attachment is liveness.** A harness exists because it is polling. Nothing has to be
//!   deregistered when one dies, and nothing can be listed that is not actually there.
//!
//! # A whole harness
//!
//! ```text
//! attach  {id, name, conversations?}    → {session, as}
//! loop:
//!   poll  {session, wait: true}         → {turn_id, text, context, conversation, agent_token,
//!                                          memory_credential?} | {}
//!                                         (+ cancelled: [turn_id], ended: [conversation])
//!   …if no turn_id: poll again at once (the host held the poll up to 25 s). A host that
//!     answers a `wait` poll at once with nothing is an old one: wait POLL_INTERVAL_MS then.
//!   chunk {session, turn_id, delta}     → {}          … as many as you like
//!   event {session, turn_id, event}     → {}          … optional: what the agent is doing
//!   complete {session, turn_id}         → {}
//!
//! outside any turn, when attach answered features: ["notice_inbox_v1"]:
//!   notice {session, notice}            → {stored, notice_id, duplicate?, clamped?}
//!                                         | {stored: false, retry_after_secs, why}
//!                                         | {stored: false, refused}
//! ```
//!
//! # Notices and the person's initiative settings
//!
//! When this desktop takes notices, the `attach` reply carries `features: ["notice_inbox_v1"]`
//! and `initiative: {quiet, off, inbox_only}`, the person's settings. Every `poll` answer carries
//! `initiative` too, so a change reaches a mind within one poll, and, when the person has
//! responded to one of THIS harness's cards, `notice_feedback: [{seq, notice_id, kind, seen_at,
//! opened_at, at}]`. Feedback comes again on every poll until one says `feedback_ack: <seq>`, and
//! across restarts. No harness sees another's. See [`crate::notice`] and
//! design/initiative-inbox-2026-10-16.md.
//!
//! The session is opaque (`s<n>-<random>` today; parse nothing out of it) and answers only whoever
//! attached it: over a socket where the kernel names the caller, every call on it must come from
//! the same account, and from the process that attached or one it started. A harness that polls
//! from a worker is fine; one that hands its session to an unrelated process is refused, and told
//! to attach again.
//!
//! The reply also carries `as`: the key the desktop lists this attach under. For a plain attach it
//! is the `id`; for a shared attach it is `<id>.<n>`, a key of its own beside the others under the
//! same id.
//!
//! # Conversations
//!
//! A harness that can hold more than one conversation at a time says `conversations: true` when
//! it attaches. Every turn names its conversation — an id the desktop issued, `c-7f3a91`, or
//! `main` — and the harness keeps a separate history for each. A harness that does not say so
//! gets every turn in `main`, exactly as before. Either way the desktop hands a conversation one
//! turn at a time: the next waits until the one in flight is completed or failed. `/stop` is the
//! one message that does not wait its turn, because it is how a person interrupts the one that is
//! running.
//!
//! Every turn also carries the conversation's `agent_token`: 128 random bits the desktop minted
//! for that agent. It changes, with `rekeyed: true`, when a turn is asked in another way than the
//! one before (spoken after typed). A harness passes it to the tools it starts for that conversation
//! (`YANTRIK_AGENT_TOKEN`), so an act can be traced to the agent that asked, and never shows it
//! to the model.
//!
//! A poll may also carry `cancelled` — turns the desktop stopped waiting for, because the person
//! stopped that agent — and `ended` — conversations the desktop ended, whose processes and
//! history the harness can let go of. Both are advisory and both can be ignored: a harness that
//! keeps working on a cancelled turn is told `{"dropped": true}` on its next call.
//!
//! Driving the desktop is deliberately NOT here. An attached harness reads and steers the OS
//! through the control surface every app already publishes — `app.describe` / `app.act`, or `yos`
//! — which exists, is permission-graded, and works the same for a harness as for anything else.
//! Putting a second way to do it in this protocol would be a second thing to keep correct.

use serde::{Deserialize, Serialize};

/// Announce yourself. Answers with a session id used by every later call.
pub const ATTACH: &str = "harness.attach";
/// Ask for a turn. Answers at once: the turn if one is waiting, `{}` if none is. With `"wait": true`
/// and nothing waiting, the host holds the poll until something arrives for the session or 25 s pass
/// (#1615); one held poll per session, a second ends the first with an empty answer.
pub const POLL: &str = "harness.poll";
/// Part of an answer, as soon as it exists.
pub const CHUNK: &str = "harness.chunk";
/// This turn is finished.
pub const COMPLETE: &str = "harness.complete";
/// This turn failed, and why.
pub const FAIL: &str = "harness.fail";
/// Leave cleanly. Not required — dropping off is also how you leave.
pub const DETACH: &str = "harness.detach";
/// What the agent is doing, beside the text: a tool call opening, its output, its end. See
/// [`crate::event`].
pub use crate::event::EVENT;
/// A card for the person, outside any turn. See [`crate::notice`].
pub use crate::notice::NOTICE;

/// Correct the line shown under this harness's name, without attaching again (the model it
/// thinks with changed). See `host/detail.rs`.
pub const DETAIL: &str = "harness.detail";

/// Every method this service answers, for the error when something else is called.
pub const METHODS: &[&str] = &[ATTACH, POLL, CHUNK, EVENT, NOTICE, DETAIL, COMPLETE, FAIL, DETACH];

/// The most one [`EVENT`] may weigh, as JSON. A command's output travels as many small
/// `tool_output` events, not one large one; an event past this is refused and counted, and the
/// turn goes on.
pub const MAX_EVENT_BYTES: usize = 64 * 1024;

/// How many agents may be live at once, across every harness. Starting one more is refused with a
/// sentence that says so; the Lens's own conversation with the answering mind is never refused.
pub const MAX_LIVE_AGENTS: usize = 6;

/// How many shared attaches may be live under one id at once. A shared attach is keyed
/// `<id>.<n>`; past this many the next is refused with a sentence naming the cap.
pub const MAX_SHARED_PER_ID: usize = 4;

/// How a tool call is written into an answer.
///
/// [`CHUNK`] carries text and nothing else, on purpose: which tools a harness has and how it
/// calls them are its own affair. But a person watching a mind work deserves to see the calls go
/// by, so a call is a line of the answer beginning with this mark —
/// `⚙️ os_act studio.generate {"args":{"prompt":"a red kite"}}`: the tool's name, what it
/// touched, and the rest of its arguments as one JSON object on the same line. That is what
/// `harnesses/lib/yantrik_harness.py` (`tool_trail`) writes, and the shell reads it back into a
/// tool block with the arguments a click away. The shell also understands the lines Hermes'
/// gateway writes on its own — `⚙️ name...`, `⚙️ name: "preview"`, and its verbose
/// `⚙️ name([...])` with the arguments on the line after — so a harness that already has a way
/// of writing a call down does not need this one.
pub const TRAIL_MARK: &str = "⚙️";

/// How long a harness may go without polling before it is considered gone.
///
/// Any session call counts, so a harness still working on a long turn keeps its place by sending
/// a chunk with an empty delta — a heartbeat that adds no text.
///
/// Generous, because a harness is usually blocked in its own long poll and a slow one must not be
/// evicted mid-answer. It only has to be shorter than a person's patience with a picker listing
/// something that is no longer there.
pub const PRESENCE_TIMEOUT_SECS: u64 = 90;

/// The poll interval a presence-only harness should use. Documented, not enforced: a presence-only
/// mind is seen but never handed a turn, so it polls only to stay listed. It must stay under
/// [`PRESENCE_TIMEOUT_SECS`].
pub const PRESENCE_POLL_SECS: u64 = 20;

/// How long a harness waits after an empty poll before asking again, when the host does not hold
/// the poll (an old host, or a poll sent without `wait`).
///
/// This used to be `MAX_POLL_MS = 30_000`, documented as "the longest a poll is held open" — and
/// nothing held a poll open for any length of time. `poll` takes the lock, pops the queue and
/// returns `{}` if it is empty, which is a deliberate and good design (it never occupies a
/// connection, so a harness cannot wedge the bus by existing). But the constant and the module
/// doc both described a long poll that was never written, and the only complete harness in the
/// tree quietly slept 300ms in a loop to work around the contract it had been handed.
///
/// A published protocol that describes something other than what the server does is the single
/// most expensive kind of wrong here: a harness is written by someone who has this file and no
/// access to the host, and every one of them would have written `timeout_ms: 30000`, got an empty
/// answer in a millisecond, and spun a core.
///
/// So: this is the client's wait, it is named for what it is, and 200ms is what the host's own
/// `poll_interval()` has always returned. Nobody notices 200ms in front of a model call.
pub const POLL_INTERVAL_MS: u64 = 200;

/// What a harness says about itself when it attaches.
///
/// It says this; nothing else does. There is no config file describing a harness, because the
/// harness is the authority on what it is and on this OS a thing that is not attached does not
/// exist.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attach {
    /// Stable, and what a person types to select it: `mind`, `hermes`, `openclaw`.
    pub id: String,
    /// What the picker shows.
    pub name: String,
    /// Optional, for the panel: model, version, where it is running.
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub memory: bool,
    /// Marks what it recalls: every read of the person's memory is written as a mark of the chat (`memory_recall`, ...), so that the desktop
    /// can judge what may be read aloud (#2111). A harness that does not say so, or that looks into its memory unmarked, is not read aloud.
    #[serde(default)]
    pub marks_recall: bool,
    /// Can hold more than one conversation at once, each with its own history. Without it every
    /// turn is in the one conversation, `main`, and the desktop says so rather than pretending.
    #[serde(default)]
    pub conversations: bool,
    /// Reads the conversation handed over from another mind (#245) out of the turn's context, as
    /// `context.handover` = `{from, text}`, and wants the person's own words alone in `text`.
    /// Without it the hand-over is put in front of the person's words, as it always was, which a
    /// mind has to tell apart from what the person said: the Mind took one for the person's answer
    /// to its own question and filed it in their profile (yantrik-mind F28, 2026-09-27).
    #[serde(default)]
    pub handover_context: bool,
    /// Keeps the person's chat itself across its own re-attach (Hermes: its session store is on disk), so the desktop does not tell it
    /// again what was said (`Host::chat_standing`, #2128). A harness that does not say so, or whose loop was not taken back through
    /// `resume`, is told after a new attach. Saying it wrongly costs the harness its own hand-over and nothing else.
    #[serde(default)]
    pub keeps_chat: bool,
    /// Booted with no model to think with (yantrik-mind E.SOCK2b: the placeholder that says "not
    /// set up yet — say hello"). The first run may then give it the person's pick through the
    /// gateway with no question. False, the default, is what an older mind reads as: it has a
    /// provider of its own and is asked first.
    #[serde(default)]
    pub needs_model: bool,
    /// What this harness was doing for a desktop it lost (#246): each conversation it still
    /// holds, with the agent token the desktop gave it, and the turn it is still answering in
    /// it, if any. A shell that restarted mid-answer used to fail every one of them, so the
    /// answer had nowhere to go, the harness dropped the turn, and a library harness stopped
    /// its mind. Given this, the desktop takes the conversations back under the same tokens and
    /// re-opens the turns, and the harness carries on under the ids the reply maps them to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resume: Vec<Resume>,
    /// Attach beside any other attach under this id rather than replacing it. The host gives a
    /// shared attach its own key, `<id>.<n>`, in the reply's `as`; every later call names it by
    /// its session as before. A mind started in a terminal attaches shared.
    #[serde(default)]
    pub shared: bool,
    /// Takes turns from the desktop. `false` is presence-only: the mind is seen, its acts carry
    /// its token, and the desktop never queues a turn for it.
    #[serde(default = "yes")]
    pub takes_turns: bool,
    /// This mind acts with the desktop's tools and nothing else: it has no shell, no program runner and
    /// no file tool of its own. Only such a mind, under the mind account, is given what was heard with
    /// no key pressed or came from a phone. Absent means that it has one.
    #[serde(default)]
    pub no_shell_of_its_own: bool,
    /// Asks for a second token, for the harness's own background work (`hermes:gateway`): the
    /// reply carries it as `gateway_token`. A harness whose tools bridge is started by the
    /// harness's runtime, not by the harness itself, runs under the mind account's door
    /// (#411) with no way to hand that bridge a conversation's token; this is the token it
    /// uses instead. It is held while the attach lives, with the harness's reach, takes no
    /// turns, and is never the person's chat: the Lens's + does not clear its taint.
    #[serde(default)]
    pub gateway: bool,
}

fn yes() -> bool {
    true
}

/// One conversation a re-attaching harness still holds. See [`Attach::resume`].
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Resume {
    /// `main`, or an id the desktop issued (`c-7f3a91`).
    pub conversation: String,
    /// The token the desktop gave this conversation's agent. It is taken back only when it is
    /// one the desktop could have minted and no live agent holds it.
    pub agent_token: String,
    /// The turn this harness is still answering in it, under the id the lost desktop gave it.
    #[serde(default)]
    pub turn_id: Option<u64>,
    /// What that turn asked, so the desktop can say what is being picked up.
    #[serde(default)]
    pub prompt: String,
}

/// Where a turn came from (design/channels-2026-09-29.md). A mind reads it for register — terse
/// on a phone — and for what to send back; a harness that ignores it is unaffected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// `lens` for the desk, else the channel: `telegram`, `signal`, `slack`, `discord`, `matrix`,
    /// `irc`, `whatsapp`, `native`.
    pub channel: String,
    /// Asked from away from the machine. While it is, the desktop holds the agent answering it to
    /// `standard`: what a stolen phone could ask for is less than what the person at the keyboard
    /// can.
    pub remote: bool,
    /// Who asked, as the person is named on that channel.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub person: String,
    /// What an answer may carry there: `text`, `voice`, `photo`, `buttons`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carries: Vec<String>,
    /// Who else can read the channel: `local` (the desk), `e2e` (end-to-end to this box), or
    /// `provider-readable` (the channel's operator can read it, as Telegram can a bot's chats).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trust: String,
    /// The screen is locked, and what of it is open to this turn (#2211). Absent while it is not locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<Locked>,
}

/// What a turn from a phone may ask about while the screen is locked. The desktop's doors hold it to that too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locked {
    pub open: Vec<String>,
    /// Each with the sentence that is the whole answer to a question about it.
    pub shut: std::collections::BTreeMap<String, String>,
}

impl Origin {
    /// The Lens, at the desk.
    pub fn desk() -> Origin {
        Origin { channel: "lens".into(), remote: false, person: String::new(), carries: vec!["text".into()], trust: "local".into(), locked: None }
    }
}

/// What the person chose for this turn in the picker (#673): the model, how hard it should think,
/// and the files they handed over. Credential-free, like everything else here: a model is named,
/// never reached — `<account>/<model>` at the local model gateway, which a harness was pointed at
/// once ("Use Yantrik models") and which holds the keys. Every field is optional, and a harness
/// that does not know `options` ignores it and answers as it always did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnOptions {
    /// `<account>/<model>`, as the gateway's `/v1/models` lists it. Empty: the harness's own choice.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// `easy`, `medium`, `high` or `xhigh`; sent only for a model that thinks. The gateway turns it
    /// into the provider's own knob when it is sent as the request's `effort`; a harness with its
    /// own models maps it to whatever it has (a step budget), or ignores it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
    /// Files the person handed over with this message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl TurnOptions {
    pub fn is_empty(&self) -> bool {
        self.model.is_empty() && self.effort.is_empty() && self.attachments.is_empty()
    }
}

/// A file the person handed over to the mind, with the provenance the mind's egress planner reads
/// it by: the person gave it, here, now. A handed-over file is a valid source for what a mind may
/// look up or send on the person's behalf, as their own words are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// The file's name, as shown on the chip.
    pub name: String,
    /// Where it is, absolute. A harness running as the person reads it there; one running as an
    /// account of its own (the Mind) may not be able to, and reads `content_b64`.
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
    pub size: u64,
    /// SHA-256 of the content as hex, so a mind can tell it read the file that was handed over.
    pub sha256: String,
    /// Always `"person"`: who handed it over. With `via` and `at`, the provenance.
    pub handed_over_by: String,
    /// Where: `lens` (the ask bar), `mind-panel`.
    pub via: String,
    /// When, RFC 3339.
    pub at: String,
    /// The whole file as base64, for a file up to 1 MiB (and 4 MiB a turn); empty above that.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content_b64: String,
}

/// One turn handed to a harness.
#[derive(Clone, Serialize, Deserialize)]
pub struct Assignment {
    pub turn_id: u64,
    pub text: String,
    /// What the desktop knows about where the turn came from, as a JSON object in a string:
    /// `{"machine": {"place": {"city", "region", "country"}, "timezone", "home"}}`, each part
    /// present only when known. `home` is the person's home directory, what `~` means in what they
    /// say; a harness running as an account of its own has a different one and may not see it. Facts about the machine, never configuration for the harness. Optional, and
    /// safe to ignore.
    ///
    /// It may also carry `"notes": ["…"]`: what the desktop has to tell this agent since its last
    /// turn that none of its own calls carried — a command that finished after the call that
    /// started it had returned, with its exit code and last lines. Each note is a sentence meant
    /// for the model, delivered once; a harness that shows the model nothing else of the context
    /// should show it these (pi puts them in front of the person's message).
    #[serde(default)]
    pub context: Option<String>,
    /// Which conversation this turn belongs to: an id the desktop issued (`c-7f3a91`), or `main`.
    /// A harness that did not attach with `conversations` only ever sees `main`.
    #[serde(default)]
    pub conversation: String,
    /// The agent's token: 128 random bits as hex, the same for every turn of this conversation that
    /// was asked in the same way (`rekeyed` says when it changed).
    /// Passed to the tools the harness starts for it as `YANTRIK_AGENT_TOKEN`; never shown to
    /// the model and never written to a log.
    #[serde(default)]
    pub agent_token: String,
    /// `agent_token` is a new one for the same conversation: this turn was asked in another way than
    /// the last (spoken after typed, say). The tools the harness starts from here on are given the
    /// new one; what the old one started goes on under the old one. Absent when it is the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rekeyed: bool,
    /// The agent's credential for the person's memory (#447): `mem-` and 256 random bits, the same
    /// for every turn while the agent lives, present only when the person has granted this mind
    /// some use of their memory. What the harness presents to the memory server, which asks the
    /// desktop what it may do; like the token, never shown to the model and never logged.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memory_credential: String,
    /// Where to present `memory_credential` (#447): the person's memory server, as
    /// `unix:/run/yantrik-mind/<uid>/memory.sock` (HTTP path `/mcp`), sent as
    /// `Authorization: Bearer <credential>`. Only beside a credential, and absent while the
    /// desktop knows of no server to dial. Not a secret, but never shown to the model either.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub memory_url: String,
    /// Where the turn came from, when the desktop says ([`Origin`]). Absent otherwise, so the wire
    /// is unchanged for a turn that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// What the person chose for this turn ([`TurnOptions`]): model, effort, handed-over files.
    /// Absent when they chose nothing, so the wire is unchanged for a harness that never sees one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<TurnOptions>,
}

/// What stands in for a secret when a struct holding one is printed: whether there is one, never
/// what it is. A `{:?}` in a log line or a failed assertion is where a token leaks from.
fn redacted(secret: &str) -> &'static str {
    if secret.is_empty() {
        ""
    } else {
        "<redacted>"
    }
}

impl std::fmt::Debug for Resume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resume")
            .field("conversation", &self.conversation)
            .field("agent_token", &redacted(&self.agent_token))
            .field("turn_id", &self.turn_id)
            .field("prompt", &self.prompt)
            .finish()
    }
}

impl std::fmt::Debug for Assignment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assignment")
            .field("turn_id", &self.turn_id)
            .field("text", &self.text)
            .field("context", &self.context)
            .field("conversation", &self.conversation)
            .field("agent_token", &redacted(&self.agent_token))
            .field("memory_credential", &redacted(&self.memory_credential))
            .field("memory_url", &self.memory_url)
            .field("origin", &self.origin)
            .field("options", &self.options)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_announces_itself_with_almost_nothing() {
        // The shortest thing that can attach. Everything optional is genuinely optional, because
        // requiring a field is requiring every harness author to have an opinion about it.
        let attach: Attach = serde_json::from_str(r#"{"id":"mind","name":"Yantrik Mind"}"#).unwrap();
        assert_eq!(attach.id, "mind");
        assert!(!attach.tools);
        assert_eq!(attach.detail, None);
    }

    #[test]
    fn there_is_nowhere_to_put_an_endpoint_or_a_key() {
        // The whole correction this protocol exists to encode: a harness manages its own models,
        // endpoints and credentials. If this struct ever grows a field for one, the OS has gone
        // back to configuring things it does not own.
        let json = serde_json::to_value(Attach {
            id: "mind".into(),
            name: "Mind".into(),
            detail: Some("qwen2.5 on node1".into()),
            tools: true,
            memory: true,
            marks_recall: true,
            conversations: true,
            handover_context: true,
            keeps_chat: false,
            needs_model: false,
            resume: Vec::new(),
            shared: false,
            takes_turns: true,
            no_shell_of_its_own: false,
            gateway: false,
        })
        .unwrap();
        let keys: Vec<&str> = json.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        for forbidden in ["endpoint", "model", "api_key", "api_key_env", "command", "url"] {
            assert!(!keys.contains(&forbidden), "`{forbidden}` has no business in this protocol");
        }
    }

    #[test]
    fn an_assignment_carries_the_turn_and_nothing_about_who_answers_it() {
        let a: Assignment =
            serde_json::from_str(r#"{"turn_id":7,"text":"what is open?"}"#).unwrap();
        assert_eq!(a.turn_id, 7);
        assert_eq!(a.context, None);
        // An assignment from an older desktop has no conversation; it is the one conversation.
        assert_eq!(a.conversation, "");
    }

    #[test]
    fn a_turn_that_says_no_origin_is_the_wire_it_was_and_one_that_does_carries_it() {
        let mut turn = Assignment {
            turn_id: 1,
            text: "hi".into(),
            context: None,
            conversation: "main".into(),
            agent_token: String::new(),
            rekeyed: false,
            memory_credential: String::new(),
            memory_url: String::new(),
            origin: None,
            options: None,
        };
        let wire = serde_json::to_value(&turn).unwrap();
        assert!(wire.get("origin").is_none(), "{wire}");
        turn.origin = Some(Origin {
            channel: "signal".into(),
            remote: true,
            person: "Pranab".into(),
            carries: vec!["text".into(), "voice".into()],
            trust: "e2e".into(),
            locked: None,
        });
        let wire = serde_json::to_value(&turn).unwrap();
        assert_eq!(wire["origin"]["channel"], "signal");
        assert_eq!(wire["origin"]["remote"], true);
        let back: Assignment = serde_json::from_value(wire).unwrap();
        assert_eq!(back.origin, turn.origin);
        let old: Assignment = serde_json::from_str(r#"{"turn_id":2,"text":"x"}"#).unwrap();
        assert!(old.origin.is_none(), "a turn from an older desktop reads as saying nothing");
        assert!(!Origin::desk().remote);
    }

    #[test]
    fn printing_a_turn_or_a_resume_never_prints_its_secrets() {
        let token = "0123456789abcdef0123456789abcdef";
        let credential = format!("mem-{}", "a".repeat(64));
        let turn = Assignment {
            turn_id: 7,
            text: "hello".into(),
            context: None,
            conversation: "main".into(),
            agent_token: token.into(),
            rekeyed: false,
            memory_credential: credential.clone(),
            memory_url: "unix:/run/yantrik-mind/1000/memory.sock".into(),
            origin: None,
            options: None,
        };
        let resume = Resume { conversation: "main".into(), agent_token: token.into(), turn_id: Some(7), prompt: "hi".into() };
        for printed in [format!("{turn:?}"), format!("{resume:?}"), format!("{:#?}", Attach {
            id: "pi".into(),
            name: "Pi".into(),
            detail: None,
            tools: false,
            memory: false,
            marks_recall: false,
            conversations: true,
            handover_context: false,
            keeps_chat: false,
            needs_model: false,
            resume: vec![resume.clone()],
            shared: false,
            takes_turns: true,
            no_shell_of_its_own: false,
            gateway: false,
        })] {
            assert!(!printed.contains(token) && !printed.contains(&credential), "{printed}");
            assert!(printed.contains("<redacted>"), "it says one is there: {printed}");
        }
        assert!(format!("{turn:?}").contains("hello"), "the rest is printed as it was");
    }

    #[test]
    fn turn_options_travel_when_chosen_and_carry_nothing_that_reaches_a_model() {
        let mut turn: Assignment = serde_json::from_str(r#"{"turn_id":3,"text":"look at this"}"#).unwrap();
        assert!(turn.options.is_none(), "a turn from an older desktop chose nothing");
        assert!(serde_json::to_value(&turn).unwrap().get("options").is_none(), "and says nothing");
        turn.options = Some(TurnOptions {
            model: "ollama-cloud/deepseek-v4.1-flash".into(),
            effort: "high".into(),
            attachments: vec![Attachment {
                name: "plan.md".into(),
                path: "/home/p/plan.md".into(),
                mime: "text/markdown".into(),
                size: 5,
                sha256: "ab".repeat(32),
                handed_over_by: "person".into(),
                via: "lens".into(),
                at: "2026-10-06T10:00:00Z".into(),
                content_b64: "aGVsbG8=".into(),
            }],
        });
        let wire = serde_json::to_value(&turn).unwrap();
        assert_eq!(wire["options"]["model"], "ollama-cloud/deepseek-v4.1-flash");
        assert_eq!(wire["options"]["effort"], "high");
        assert_eq!(wire["options"]["attachments"][0]["handed_over_by"], "person");
        let back: Assignment = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(back.options, turn.options);
        // Credential-free: a model is named, never reached, and nothing in the options is a way in.
        let opts = wire["options"].as_object().unwrap();
        let mut keys: Vec<&str> = opts.keys().map(|k| k.as_str()).collect();
        keys.extend(wire["options"]["attachments"][0].as_object().unwrap().keys().map(|k| k.as_str()));
        for forbidden in ["endpoint", "base_url", "url", "api_key", "key", "token", "password", "secret"] {
            assert!(!keys.contains(&forbidden), "`{forbidden}` has no business in turn options");
        }
        // Only what was chosen is sent.
        let only_effort = TurnOptions { effort: "easy".into(), ..TurnOptions::default() };
        assert_eq!(serde_json::to_value(&only_effort).unwrap(), serde_json::json!({"effort": "easy"}));
        assert!(TurnOptions::default().is_empty());
    }

    #[test]
    fn a_harness_that_says_nothing_about_conversations_holds_one() {
        let attach: Attach = serde_json::from_str(r#"{"id":"hermes","name":"Hermes"}"#).unwrap();
        assert!(!attach.conversations);
        let attach: Attach =
            serde_json::from_str(r#"{"id":"pi","name":"Pi","conversations":true}"#).unwrap();
        assert!(attach.conversations);
    }

    #[test]
    fn the_notice_method_is_one_of_the_methods() {
        assert!(METHODS.contains(&NOTICE));
        assert_eq!(NOTICE, "harness.notice");
    }

    #[test]
    fn the_event_method_is_one_of_the_methods() {
        assert!(METHODS.contains(&EVENT));
        assert_eq!(EVENT, "harness.event");
    }
}
