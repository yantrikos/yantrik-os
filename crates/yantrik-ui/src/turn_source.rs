//! Who is behind the words a chat turn carries: the person at the Lens, or a program calling the shell.
//!
//! A turn is the person's only when the sender says so (`CompanionCommand::SendMessage::person`),
//! and only the Lens, the chat, voice and the person's own channel say it. The shell's
//! `send_message` action drives the same callback the Lens does, so that the answer streams the
//! same way; that call is a program on the control socket and must not read as someone typing. It
//! says so here, for the length of the callback, and `typed()` reads it where the turn is sent.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::mind_view::{requester_now, Requester};

/// How many turns the person started are being answered by the companion's worker right now. The worker
/// takes one command at a time, so this is 0 or 1; a count, not a flag, so that a nested guard cannot end
/// the outer one.
///
/// **Known residual: this record is process-wide, not per caller.** While a person's turn runs, any
/// other in-process caller the shell classes as "the companion" (a chat-router reply, a future
/// scheduler) passes this second line too. The companion's own thread-local gate
/// (`check_call` → `person_started()`) still refuses such a caller; this line is a second check, not the
/// only one. Closing it means a per-turn nonce the worker attaches on its own thread; not done, since
/// it would add a secret to the socket protocol for a window of one turn.
static PERSONS_TURNS: AtomicUsize = AtomicUsize::new(0);

/// How many apps `show_app` has opened in the turn the person started that is running now (#1774).
/// Reset when the outermost such turn begins, so it is the shell's own count and not the caller's.
static SHOWN_THIS_TURN: AtomicUsize = AtomicUsize::new(0);

/// The same count for the attached minds, per agent, from zero at each turn begun for it
/// ([`attached_turn_begins`]). There was one count for every mind, and only the companion's turns
/// started it again: after three apps in the life of the shell, no attached mind could open one (541,
/// 22 December).
static SHOWN_BY_ATTACHED: std::sync::Mutex<Option<std::collections::HashMap<String, u32>>> = std::sync::Mutex::new(None);

fn by_attached<R>(f: impl FnOnce(&mut std::collections::HashMap<String, u32>) -> R) -> R {
    f(SHOWN_BY_ATTACHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// Apps opened for the person so far in this turn: the attached mind's own, or the companion's.
pub fn shown_this_turn(attached: Option<&crate::agents::AgentId>) -> u32 {
    match attached {
        Some(agent) => by_attached(|m| m.get(&agent.0).copied().unwrap_or(0)),
        None => SHOWN_THIS_TURN.load(Ordering::SeqCst) as u32,
    }
}

/// An app was opened for the person in this turn.
pub fn note_shown(attached: Option<&crate::agents::AgentId>) {
    match attached {
        Some(agent) => by_attached(|m| *m.entry(agent.0.clone()).or_insert(0) += 1),
        None => {
            SHOWN_THIS_TURN.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// A turn begins for `agent` (`turn_now::begin`): its count starts again.
pub fn attached_turn_begins(agent: &str) {
    by_attached(|m| m.remove(agent));
}

thread_local! {
    /// Turns of the person's own words this thread is answering: what it does inside one (learning
    /// from the exchange, the narrative) is the turn's own tail, not work started beside it.
    static IN_PERSONS_TURN: Cell<u32> = const { Cell::new(0) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Typed,
    Spoken,
    Program,
}

thread_local! {
    static SOURCE: Cell<Source> = const { Cell::new(Source::Typed) };
}

pub fn source() -> Source {
    SOURCE.with(Cell::get)
}

fn scoped<R>(origin: Source, f: impl FnOnce() -> R) -> R {
    struct Reset(Source);
    impl Drop for Reset {
        fn drop(&mut self) {
            SOURCE.with(|c| c.set(self.0));
        }
    }
    let _reset = Reset(SOURCE.with(|c| c.replace(origin)));
    f()
}

/// A socket call always wins, including if it re-enters a spoken callback. Its words are asked as the
/// call itself was, and never better than by a program.
pub fn from_the_socket<R>(f: impl FnOnce() -> R) -> R {
    witnessed(crate::talk_request::of_the_call().inherit(Origin::Program), || scoped(Source::Program, f))
}

/// How the turn that is being sent now began, to be taken to where it is sent later: a message held for the vault or for a change of
/// model is still a spoken one when it is sent (`Carried::run`).
#[derive(Clone, Copy)]
pub struct Carried(Source, Origin);

// Input method (including the default Typed) describes presentation. A
// physical press is separate evidence. Never infer one from the spoken bit,
// recognition confidence or the fact that a turn is visible in the Lens.
use yantrik_talk::Origin;

thread_local! {
    static WITNESS: Cell<Option<Origin>> = const { Cell::new(None) };
}

/// How the words being sent on this thread were asked: what the turn's token is made for.
pub(crate) fn request_origin() -> Origin {
    WITNESS.get().unwrap_or_else(|| {
        if source() == Source::Typed && FROM_COMPOSER.get() {
            Origin::Pressed
        } else {
            Origin::Heard
        }
    })
}

/// [`request_origin`], and whether it was really a voice that said the words.
pub(crate) fn request_asked() -> yantrik_harness::host::Asked {
    let origin = request_origin();
    yantrik_harness::host::Asked { origin, voice: origin == Origin::Heard && source() == Source::Spoken }
}

fn witnessed<R>(mark: Origin, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<Origin>);
    impl Drop for Reset {
        fn drop(&mut self) {
            WITNESS.set(self.0);
        }
    }
    let previous = WITNESS.get();
    let _reset = Reset(previous);
    WITNESS.set(Some(previous.map_or(mark, |parent| parent.inherit(mark))));
    f()
}

/// Words that waited in the queue go as they were asked when they were put there.
pub(crate) fn asked_as<R>(asked: Origin, f: impl FnOnce() -> R) -> R {
    witnessed(asked, f)
}

/// Called at delivery of the local key or chat microphone transcript only.
/// This grants no permission to use the direct-command lane.
pub(crate) fn mic_press<R>(f: impl FnOnce() -> R) -> R {
    witnessed(Origin::Pressed, f)
}

/// Words the person typed in another field of the shell than the composer, sent with Enter: a typed
/// submission, with no word about the direct lane. Not for a card, a starter or Try again, whose words
/// were there already.
pub(crate) fn typed_in_a_field<R>(f: impl FnOnce() -> R) -> R {
    witnessed(Origin::Pressed, f)
}

/// The shell's own send callbacks, where a tap on a card, a starter or Try again arrives: the words stood there, and the person sent
/// them. It is a press as Enter is, and no word about the direct lane. What says how it was asked already (the socket, the
/// microphone, the queue) is left as it is, and words sent anywhere else with no such word are no press.
pub(crate) fn from_a_tap<R>(f: impl FnOnce() -> R) -> R {
    if source() == Source::Typed && WITNESS.get().is_none() {
        witnessed(Origin::Pressed, f)
    } else {
        f()
    }
}

pub fn carried() -> Carried {
    Carried(source(), request_origin())
}

impl Carried {
    /// Run `f` as the turn it was carried from. A call on the control socket still wins.
    pub fn run<R>(self, f: impl FnOnce() -> R) -> R {
        witnessed(self.1, || if source() == Source::Program { f() } else { scoped(self.0, f) })
    }
}

/// Mark only the synchronous send of the runtime's transcript.
pub fn spoken<R>(f: impl FnOnce() -> R) -> R {
    if source() == Source::Program {
        f()
    } else {
        witnessed(WITNESS.get().unwrap_or_default(), || scoped(Source::Spoken, f))
    }
}

thread_local! {
    /// Set for the length of the Lens composer's own Enter (`App::typed-message`), and never otherwise.
    static FROM_COMPOSER: Cell<bool> = const { Cell::new(false) };
}

/// The composer's own Enter: words the person typed there. A suggestion card, a starter, Retry and
/// the launcher's ask send the same message and do not run inside this (#1931).
pub fn from_the_composer<R>(f: impl FnOnce() -> R) -> R {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            FROM_COMPOSER.with(|c| c.set(self.0));
        }
    }
    let _reset = Reset(FROM_COMPOSER.with(|c| c.replace(true)));
    f()
}

/// One of the three first tasks the desktop itself offers, pressed (#1989): sent as the person's own words, so that the desktop does
/// it at once with no mind, as it says it will. Only a sentence that is **exactly** one of `lens::FIRST_TASKS`, constants written in
/// this program: the words of a card, a mail, a page or a mind are never one, and a call from the socket is a program whatever it says
/// (`lane_origin` reads that first). Any other text is sent as it always was. The rules of who may ask the lane are not touched.
pub fn first_task_pressed<R>(text: &str, f: impl FnOnce() -> R) -> R {
    if crate::lens::FIRST_TASKS.contains(&text) {
        from_the_composer(f)
    } else {
        f()
    }
}

thread_local! {
    /// Set for the length of the send of one press-to-talk transcript that is sure, and never otherwise. It holds
    /// the proof `yantrik_say::heard::judge` makes: there is no flag to set, only that value.
    static PRESSED: Cell<Option<yantrik_say::heard::Sure>> = const { Cell::new(None) };
}

/// The transcript of one press of the push-to-talk key: one whole utterance the engine is sure of. Only
/// `voice.rs` calls this (a scan in `say_lane.rs` holds it to that): follow mode, barge-in, a wake word, a
/// phone and a page's sound are `spoken()` and never the lane's. A program on the socket still wins.
pub fn spoken_from_press<R>(sure: yantrik_say::heard::Sure, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<yantrik_say::heard::Sure>);
    impl Drop for Reset {
        fn drop(&mut self) {
            PRESSED.with(|c| c.set(self.0));
        }
    }
    spoken(|| {
        let _reset = Reset(PRESSED.with(|c| c.replace(Some(sure))));
        f()
    })
}

/// Where the words being sent on this thread came from, as the direct lane tells them apart.
pub fn lane_origin() -> yantrik_say::lane::Origin {
    use yantrik_say::lane::Origin;
    match source() {
        Source::Program => Origin::Program,
        Source::Spoken => PRESSED.with(Cell::get).map_or(Origin::Spoken, Origin::Pressed),
        Source::Typed if FROM_COMPOSER.with(Cell::get) => Origin::Typed,
        Source::Typed => Origin::Tapped,
    }
}

/// Existing Lens and queue callers use this as the person-turn bit for typed and spoken words.
pub fn typed() -> bool {
    matches!(source(), Source::Typed | Source::Spoken)
}

#[cfg(test)]
mod origin_tests {
    use super::*;

    #[test]
    fn speech_is_personal_but_socket_calls_win_in_either_order() {
        assert_eq!(source(), Source::Typed);
        spoken(|| {
            assert_eq!(source(), Source::Spoken);
            assert!(typed());
            from_the_socket(|| {
                assert_eq!(source(), Source::Program);
                assert!(!typed());
                spoken(|| assert_eq!(source(), Source::Program));
            });
            assert_eq!(source(), Source::Spoken);
        });
        assert_eq!(source(), Source::Typed);
    }

    #[test]
    fn a_request_keeps_the_press_and_never_the_lane_shortcut() {
        use yantrik_talk::Origin::{Heard, Pressed, Program};
        assert_eq!(request_origin(), Heard);
        let typed = from_the_composer(carried);
        let key = mic_press(|| spoken(carried));
        let heard = spoken(carried);
        assert_eq!(typed.run(request_origin), Pressed);
        assert_eq!(key.run(request_origin), Pressed);
        assert_eq!(key.run(lane_origin), yantrik_say::lane::Origin::Spoken);
        let voice = |how: Carried| how.run(request_asked).voice;
        assert_eq!((voice(heard), voice(key), voice(typed), request_asked().voice), (true, false, false, false));
        assert_eq!(heard.run(request_origin), Heard);
        assert_eq!(from_the_socket(|| typed.run(request_origin)), Program);
        assert_eq!(from_the_socket(|| heard.run(request_origin)), Heard, "the stricter of the two");
        assert_eq!(typed_in_a_field(|| (request_origin(), lane_origin())), (Pressed, yantrik_say::lane::Origin::Tapped));
        assert_eq!(from_the_socket(|| typed_in_a_field(request_origin)), Program);
        assert_eq!(from_a_tap(|| (request_origin(), lane_origin())), (Pressed, yantrik_say::lane::Origin::Tapped));
        assert_eq!(from_the_socket(|| from_a_tap(request_origin)), Program);
        assert_eq!(spoken(|| from_a_tap(request_origin)), Heard);
        assert_eq!(heard.run(|| from_a_tap(request_origin)), Heard);
        assert_eq!(key.run(|| from_a_tap(request_origin)), Pressed);
        let queued = from_the_socket(carried);
        assert_eq!(queued.run(request_origin), Program);
        assert_eq!(asked_as(typed.1, request_origin), Pressed);
        assert_eq!(asked_as(heard.1, || from_the_composer(request_origin)), Heard);
        assert_eq!(heard.run(|| typed.run(request_origin)), Heard);
        assert_eq!(spoken(|| typed.run(request_origin)), Heard);
        assert_eq!(from_the_composer(|| heard.run(request_origin)), Heard);
        assert_eq!(request_origin(), Heard);
    }

    fn a_sure_press() -> yantrik_say::heard::Sure {
        use yantrik_say::heard::{judge, Bar, Confidence};
        // Numbers for this test alone; the real bar is `MEASURED_BAR`.
        let bar = Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 };
        judge(Some(bar), Some(Confidence { avg_logprob: -0.1, no_speech_prob: 0.01, min_token_logprob: -0.3 }), &yantrik_say::heard::Listened::of_a_clean_hold(), "Lock my computer.").unwrap()
    }

    #[test]
    fn a_sure_press_is_the_lanes_and_no_other_speech_is() {
        use yantrik_say::lane::Origin;
        let sure = a_sure_press();
        spoken(|| assert_eq!(lane_origin(), Origin::Spoken, "follow mode, barge-in, a wake word or an unsure press"));
        spoken_from_press(sure, || {
            assert_eq!(lane_origin(), Origin::Pressed(sure));
            assert_eq!(source(), Source::Spoken);
            from_the_socket(|| assert_eq!(lane_origin(), Origin::Program, "a program on the socket wins"));
        });
        from_the_socket(|| spoken_from_press(sure, || assert_eq!(lane_origin(), Origin::Program)));
        assert_eq!(lane_origin(), Origin::Tapped, "the mark is gone after the send");
        spoken(|| assert_eq!(lane_origin(), Origin::Spoken, "and does not stay on the thread for the next speech"));
        let _ = std::panic::catch_unwind(|| spoken_from_press(a_sure_press(), || panic!("test")));
        assert_eq!(lane_origin(), Origin::Tapped, "unwinding does not leave the mark behind");
        spoken(|| assert_eq!(lane_origin(), Origin::Spoken));
    }

    /// The proof of a press is made in one place and used in one place: `voice.rs`, where the key's transcript is scored.
    #[test]
    fn only_voice_rs_makes_and_sends_a_sure_press() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&src, &mut files);
        let mut users = Vec::new();
        for f in files {
            let name = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&f).unwrap();
            let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            for needle in ["spoken_from_press(", "heard::judge("] {
                if code.contains(needle) {
                    users.push((name.clone(), needle));
                }
            }
        }
        users.retain(|(f, _)| f != "turn_source.rs" && f != "voice.rs");
        assert!(users.is_empty(), "a sure press is made and sent in voice.rs alone: {users:?}");
        let voice = std::fs::read_to_string(src.join("voice.rs")).unwrap();
        assert_eq!(voice.matches("yantrik_say::heard::judge(").count(), 1);
        assert_eq!(voice.matches("spoken_from_press(").count(), 1);
        assert!(voice.contains("&heard.listened"), "the whole of the listening is judged: the key, the quiet before, the sound");
        assert!(voice.contains("yantrik_say::heard::MEASURED_BAR"), "the measured bar and no other");
    }

    #[test]
    fn only_the_composers_own_enter_is_typed_words_for_the_direct_lane() {
        use yantrik_say::lane::Origin;
        assert_eq!(lane_origin(), Origin::Tapped, "a card, a starter or Retry runs outside the composer");
        from_the_composer(|| {
            assert_eq!(lane_origin(), Origin::Typed);
            spoken(|| assert_eq!(lane_origin(), Origin::Spoken, "speech is not typed, from inside or out"));
            from_the_socket(|| assert_eq!(lane_origin(), Origin::Program, "a program on the socket wins"));
        });
        assert_eq!(lane_origin(), Origin::Tapped);
        let _ = std::panic::catch_unwind(|| from_the_composer(|| panic!("test")));
        assert_eq!(lane_origin(), Origin::Tapped, "unwinding does not leave the mark behind");
    }

    #[test]
    fn unwinding_does_not_leak_the_source() {
        let _ = std::panic::catch_unwind(|| spoken(|| from_the_socket(|| panic!("test"))));
        assert_eq!(source(), Source::Typed);
    }
}

/// Whether the control call being dispatched on this thread may put words in the person's chat:
/// only the person's own `yos`. The companion (this process), an agent, a mind and anything that
/// descends from one are refused, and so is any caller the shell cannot place.
pub fn refuse_unless_the_person() -> Result<(), String> {
    match requester_now() {
        Requester::Person => Ok(()),
        Requester::Mind(who) => Err(format!(
            "send_message puts words in the person's chat, and {} is calling: refused, nothing was sent. \
             An agent talks to another agent with new_agent or send_to_agent.",
            who
        )),
    }
}

/// Held by the companion's worker for the length of a turn the person started: its sender said so
/// (`CompanionCommand::SendMessage::person`), which only the Lens, chat, voice and the person's own channel
/// do. The shell reads it from its own handler threads, where the companion's thread-local mark is out of reach.
pub struct PersonsTurn(yantrik_gateway::now::Turn, Option<u64>);

/// Whether this thread is inside a turn the person started with the companion.
pub fn in_the_persons_turn() -> bool {
    IN_PERSONS_TURN.with(|c| c.get() > 0)
}

/// The worker begins answering a turn the person started.
///
/// `remote`: the person asked from a phone or channel, away from the desk. That turn is still the person's
/// (class and scheduling are unchanged) but it must not hold off the idle auto-lock: only a turn asked at the
/// desk says the person is still there (#1430).
pub fn the_persons_turn_begins(remote: bool) -> PersonsTurn {
    if PERSONS_TURNS.fetch_add(1, Ordering::SeqCst) == 0 {
        SHOWN_THIS_TURN.store(0, Ordering::SeqCst);
    }
    IN_PERSONS_TURN.with(|c| c.set(c.get() + 1));
    // The companion's own turn is an open turn for the gateway's "now" too (#1407).
    // A local one holds off the idle auto-lock like any turn the person started; a remote one never does (#1430).
    PersonsTurn(yantrik_gateway::now::shared().open_turn(crate::wire::harness::BUILTIN_ID), (!remote).then(crate::turn_now::persons_begin))
}

impl Drop for PersonsTurn {
    fn drop(&mut self) {
        PERSONS_TURNS.fetch_sub(1, Ordering::SeqCst);
        if let Some(id) = self.1 {
            crate::turn_now::persons_end(id);
        }
        IN_PERSONS_TURN.with(|c| c.set(c.get().saturating_sub(1)));
    }
}

/// Whether the companion is answering a turn the person started, as the shell itself recorded when it
/// dispatched it. Never anything the companion says about itself.
pub fn a_persons_turn_is_running() -> bool {
    PERSONS_TURNS.load(Ordering::SeqCst) > 0
}

/// Whether the caller of the control call being dispatched is the attached mind answering the person's
/// current turn, from the shell's own records (#1774):
///
/// - the call carries an agent token the shell believes (`calling_agent`: the token is known and the caller
///   descends from the harness that attached) and it names `agent`;
/// - the shell dispatched a turn the person typed to that very agent and it is still open
///   (`turn_now::persons_turn_open_for`, set where the Lens's turn is sent), so a token from a turn that
///   ended, another agent's token, a program's `send_message` and a scheduled turn all fail here;
/// - the agent's open turn in the store is the chat's (`TurnOrigin::Chat`), not a hand-off another agent
///   put to the same conversation.
pub fn attached_persons_turn(agent: &crate::agents::AgentId) -> bool {
    crate::turn_now::persons_turn_open_for(&agent.0)
        && crate::agents::store().read(|s| {
            s.agent(agent).and_then(|a| a.open_turn()).is_some_and(|t| t.origin == crate::agents::model::TurnOrigin::Chat)
        })
}

/// The mind calling now and the turn it answers, as the shell recorded them: the agent whose token the
/// shell believes, when the person's turn dispatched to it is the one in flight.
pub fn calling_attached_mind_in_persons_turn() -> Option<crate::agents::AgentId> {
    let agent = crate::control_agent_terminal::calling_agent()?.ok()?;
    let agent = chat_answered_by(agent, crate::conversation_allow::caller_key);
    attached_persons_turn(&agent).then_some(agent)
}

/// The chat a call belongs to. Hermes has one bridge for every turn, so its calls carry
/// `hermes:gateway` and never `hermes:main`: "Open my notes" was refused as something nobody had asked
/// for, every time (541, 22 December). `conversation_allow` already places such a call, from the host's
/// record of the turn in flight: in the Lens chat's turn it is the chat's (`<harness>:main@<scope>`), in
/// any other turn and between turns it is not, and stays the gateway's own.
fn chat_answered_by(agent: crate::agents::AgentId, placed: impl FnOnce() -> Option<String>) -> crate::agents::AgentId {
    if agent.conversation() != "gateway" {
        return agent;
    }
    let main = format!("{}:main", agent.harness());
    match placed() {
        Some(key) if key.split_once('@').is_some_and(|(chat, _)| chat == main) => crate::agents::AgentId(main),
        _ => agent,
    }
}

/// A turn the person started is being answered, by the built-in companion or by the attached mind that is
/// calling now. (`a_persons_turn_is_running` alone is the companion's worker.)
pub fn a_persons_turn_is_running_for_caller() -> bool {
    a_persons_turn_is_running() || calling_attached_mind_in_persons_turn().is_some()
}

/// Refused when the caller is the companion (this process) and no turn the person started is being answered:
/// with nobody there it must not put words in another mind's conversation, start an agent or start or steer a
/// recipe. In the person's own turn ("ask Hermes to do X" at the Lens) it may, as the companion's own gate
/// allows (`person_started`); this is the shell's second line, from what the shell recorded. An agent, which
/// has a token and a place in the Agents screen, is not the companion and is held by its own rules.
pub fn refuse_the_companion(who: &Requester) -> Result<(), String> {
    refuse_the_companion_when(who, a_persons_turn_is_running())
}

fn refuse_the_companion_when(who: &Requester, persons_turn: bool) -> Result<(), String> {
    match who {
        Requester::Mind(name) if name == "the companion" && !persons_turn => Err(
            "the companion hands no work to another agent and starts or steers no recipe with nobody there: it is \
             the person who does that, from the Agents screen or `yos`, or by asking in their own turn. Nothing was sent."
                .to_string(),
        ),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_opened_are_counted_per_turn_for_each_attached_mind() {
        use crate::agents::AgentId;
        let (a, b) = (AgentId("pi:test-shown".into()), AgentId("hermes:test-shown".into()));
        for turn in 0..3 {
            attached_turn_begins(&a.0);
            assert_eq!(shown_this_turn(Some(&a)), 0, "turn {turn} starts from none");
            (0..3).for_each(|_| note_shown(Some(&a)));
            assert_eq!(shown_this_turn(Some(&a)), 3);
        }
        assert_eq!(shown_this_turn(Some(&b)), 0, "another mind's turn has its own count");
        // The turn's begin is what starts it again, wherever a turn is begun.
        let begin = include_str!("turn_now.rs");
        let begin = &begin[begin.find("fn begin_at(").unwrap()..begin.find("pub fn mark_person_started").unwrap()];
        assert!(begin.contains("attached_turn_begins(agent)"));
    }

    #[test]
    fn a_shared_bridge_answers_for_the_chat_only_in_the_chats_own_turn() {
        use crate::agents::AgentId;
        let of = |id: &str, key: Option<&str>| chat_answered_by(AgentId(id.into()), || key.map(String::from)).0;
        assert_eq!(of("hermes:gateway", Some("hermes:main@s-1")), "hermes:main");
        // A scheduled or phone turn, between turns, and another harness's chat: not the person's chat.
        for key in [Some("hermes:gateway@turn-1000-3"), None, Some("pi:main@s-1"), Some("hermes:main")] {
            assert_eq!(of("hermes:gateway", key), "hermes:gateway", "{key:?}");
        }
        // A token of its own is what it says; nothing is looked up for it.
        for id in ["pi:main", "hermes:c-7f3a91"] {
            assert_eq!(chat_answered_by(AgentId(id.into()), || unreachable!()).0, id);
        }
    }

    #[test]
    fn a_turn_is_typed_unless_a_program_on_the_socket_is_driving_the_callback() {
        assert!(typed());
        from_the_socket(|| {
            assert!(!typed());
            from_the_socket(|| assert!(!typed()));
            assert!(!typed(), "the inner scope does not end the outer one");
        });
        assert!(typed(), "the mark ends with the call");
    }

    #[test]
    fn the_mark_ends_when_the_callback_panics() {
        let _ = std::panic::catch_unwind(|| from_the_socket(|| panic!("a handler failed")));
        assert!(typed());
    }

    #[test]
    fn the_shell_refuses_the_companion_unless_the_persons_turn_is_running_and_never_an_agent_or_the_person() {
        let companion = Requester::Mind("the companion".into());
        let said = refuse_the_companion_when(&companion, false).unwrap_err();
        assert!(said.contains("Nothing was sent"), "{said}");
        assert!(refuse_the_companion_when(&companion, true).is_ok(), "in the person's own turn");
        assert!(refuse_the_companion_when(&Requester::Person, false).is_ok());
        assert!(refuse_the_companion_when(&Requester::Mind("an agent".into()), false).is_ok());
    }

    #[test]
    fn the_persons_turn_is_recorded_for_its_length_only_and_by_the_shell() {
        let _serial = crate::turn_now::serial();
        assert!(!a_persons_turn_is_running());
        let outer = the_persons_turn_begins(false);
        assert!(a_persons_turn_is_running());
        {
            let _inner = the_persons_turn_begins(false);
        }
        assert!(a_persons_turn_is_running(), "the inner scope does not end the outer one");
        drop(outer);
        assert!(!a_persons_turn_is_running());
        // The record is set where the shell dispatches a turn from `person`, which only the person's surfaces say.
        let bridge = include_str!("bridge.rs");
        assert!(bridge.contains("the_persons_turn_begins(remote)"), "the worker records the turn from the sender's `person`");
        assert!(bridge.contains("let _person_turn = ((!is_system_generated).then("), "and only for a turn that is not system generated");
    }

    #[test]
    fn a_local_persons_turn_holds_the_idle_lock_and_a_remote_one_does_not() {
        let _serial = crate::turn_now::serial();
        let local = the_persons_turn_begins(false);
        let remote = the_persons_turn_begins(true);
        let id = local.1.expect("a turn asked at the desk registers with turn_now");
        assert!(remote.1.is_none(), "a turn from a phone or channel does not: the person is away from the desk");
        assert!(a_persons_turn_is_running(), "both are still the person's turn for the shell");
        assert_eq!(crate::turn_now::hold_at(std::time::Instant::now()), crate::turn_now::Hold::Open);
        drop(local);
        drop(remote);
        let _ = id;
        // The worker passes the sender's `remote` through, so the person's own phone cannot keep the desk unlocked.
        let bridge = include_str!("bridge.rs");
        assert!(bridge.contains("the_persons_turn_begins(remote)"));
    }

    #[test]
    fn every_hand_off_goes_through_the_companion_check_and_send_to_agent_is_sensitive() {
        let production = include_str!("control_agents.rs").split("#[cfg(test)]").next().unwrap();
        assert!(production.contains("turn_source::refuse_the_companion(&crate::mind_view::requester_now())?;\n    let caller = caller()?;"), "delegating_caller asks the shell who is calling");
        assert_eq!(production.matches("delegating_caller()?").count(), 3, "new_agent, send_to_agent, hand_off");
        let send = production.split("\"send_to_agent\",").nth(1).unwrap().split("Action::new(").next().unwrap();
        assert!(send.contains(".risk(\"sensitive\")"), "send_to_agent is graded sensitive");
    }

    fn mind(name: &str) -> crate::agents::AgentId {
        crate::agents::AgentId::new(name, crate::agents::AgentId::MAIN)
    }

    #[test]
    fn an_attached_mind_is_in_the_persons_turn_only_for_the_turn_the_shell_dispatched_to_it() {
        let _serial = crate::turn_now::serial();
        let (mind_a, other) = (mind("mind-1774-a"), mind("mind-1774-b"));
        // No turn at all: refused.
        assert!(!attached_persons_turn(&mind_a));
        // The Lens turn the person typed, dispatched to `mind_a`.
        crate::agents::store().upsert_agent(crate::agents::AgentMeta::new(mind_a.clone(), "mind"));
        crate::agents::store().open_chat_turn(&mind_a, "open the Notes app");
        crate::turn_now::mark_person_started(&mind_a.0);
        assert!(attached_persons_turn(&mind_a), "the mind answering the person's current turn");
        assert!(!attached_persons_turn(&other), "another agent's token inside the person's turn");
        // Once the turn ends, the same mind's token is stale.
        crate::agents::store().close_turn(&mind_a, true);
        assert!(!attached_persons_turn(&mind_a), "a token from an earlier turn");
        // A program's send_message to the mind is a turn, but not typed.
        crate::agents::store().open_chat_turn(&mind_a, "scheduled");
        assert!(!attached_persons_turn(&mind_a), "not marked as the person's");
        crate::agents::store().close_turn(&mind_a, true);
        // A hand-off put to the same conversation by another agent is not the person's turn.
        crate::agents::store().open_turn(&mind_a, "hand-off");
        crate::turn_now::begin(&mind_a.0, mind_a.harness());
        crate::turn_now::mark_person_started(&mind_a.0);
        assert!(!attached_persons_turn(&mind_a), "an agent-origin turn is a hand-off");
        crate::agents::store().close_turn(&mind_a, true);
        assert!(!attached_persons_turn(&mind_a));
    }

    #[test]
    fn a_new_turn_for_the_same_mind_is_not_the_persons_until_the_shell_says_so() {
        let _serial = crate::turn_now::serial();
        let id = mind("mind-1774-c");
        crate::agents::store().upsert_agent(crate::agents::AgentMeta::new(id.clone(), "mind"));
        crate::agents::store().open_chat_turn(&id, "typed");
        crate::turn_now::mark_person_started(&id.0);
        assert!(attached_persons_turn(&id));
        crate::agents::store().open_chat_turn(&id, "from a program");
        assert!(!attached_persons_turn(&id), "begin clears the mark of the turn it replaces");
        crate::agents::store().close_turn(&id, true);
    }

    #[test]
    fn the_show_reads_the_shells_record_and_the_lens_marks_only_typed_turns() {
        // The one place the shell places a caller for a show, `show_to_person` and `files_open` alike (#2153).
        let placed = include_str!("show_turn.rs");
        assert!(placed.contains("calling_attached_mind_in_persons_turn()"));
        assert!(include_str!("control.rs").contains("show_turn::place("));
        let feed = include_str!("agents/feed.rs");
        assert_eq!(feed.matches("if typed {").count(), 2, "both places a Lens turn opens mark it only when typed");
        let chat = include_str!("wire/chat.rs");
        assert!(chat.contains("let active = host.map(|h| h.active_id())") && chat.contains("super::harness::BUILTIN_ID.to_string()"));
        assert!(chat.contains("lens_submission(&active, text, answer, typed, key)"));
    }
}
