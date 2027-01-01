use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_talk::Origin::{self, *};

use super::*;
use crate::{protocol, Turn};

/// The mind account of these tests.
pub(in crate::host) const MIND: u32 = 977;

/// What the shell keeps, in memory: it outlives a host, as the shell's file outlives the shell.
#[derive(Default)]
pub(in crate::host) struct Book {
    kept: Mutex<Vec<(AgentId, Vec<(String, Origin)>)>>,
    asked_to_keep: Mutex<Vec<(AgentId, Vec<(String, Origin)>)>>,
    full: AtomicBool,
}

impl Witness for Book {
    fn mind_account(&self, uid: u32) -> bool {
        uid == MIND
    }

    fn keep(&self, agent: &AgentId, tokens: &[(String, Origin)]) -> Result<(), String> {
        self.asked_to_keep.lock().unwrap().push((agent.clone(), tokens.to_vec()));
        if self.full.load(Ordering::SeqCst) {
            return Err("no room".into());
        }
        let mut kept = self.kept.lock().unwrap();
        let mut all: Vec<_> = tokens.iter().filter(|(_, o)| *o >= Heard).cloned().collect();
        let before = kept.iter().filter(|(a, _)| a == agent).flat_map(|(_, t)| t).filter(|(t, _)| !tokens.iter().any(|(n, _)| n == t));
        all.extend(before.cloned().collect::<Vec<_>>());
        kept.retain(|(a, _)| a != agent);
        kept.push((agent.clone(), all));
        Ok(())
    }

    fn kept(&self, _: &AgentId, token: &str) -> Origin {
        self.kept.lock().unwrap().iter().flat_map(|(_, t)| t).find(|(t, _)| t == token).map_or(Program, |(_, o)| *o)
    }

    fn ended(&self, agent: &AgentId) {
        self.kept.lock().unwrap().retain(|(a, _)| a != agent);
    }
}

struct Desk {
    book: Arc<Book>,
    host: Host,
    session: String,
}

/// What Yantrik Mind says when it attaches.
fn the_mind() -> Value {
    json!({ "id": "mind", "name": "Yantrik Mind", "conversations": true, "no_shell_of_its_own": true })
}

impl Desk {
    fn new() -> Desk {
        Desk::with(Arc::default(), the_mind())
    }

    fn with(book: Arc<Book>, hello: Value) -> Desk {
        let host = Host::new(vec![]).with_witness(book.clone()).with_liveness(|_| true);
        let mut desk = Desk { book, host, session: String::new() };
        desk.attach(hello);
        desk
    }

    fn attach(&mut self, hello: Value) -> Value {
        let reply = self.host.handle_from(protocol::ATTACH, &hello, Some(99), Some(MIND)).unwrap();
        self.session = reply["session"].as_str().unwrap().to_string();
        reply
    }

    fn back(&mut self, entry: Value) -> Value {
        let mut hello = the_mind();
        hello["resume"] = json!([entry]);
        self.attach(hello)
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        self.host.handle_from(method, &params, Some(99), Some(MIND)).unwrap()
    }

    fn main(&self) -> AgentId {
        self.host.ensure_main("mind").unwrap()
    }

    fn poll(&self) -> Value {
        self.rpc(protocol::POLL, json!({ "session": self.session }))
    }

    fn take(&self, text: &str, asked: Origin) -> Value {
        let _answer = self.host.send_to(&self.main(), Turn::new(text).asked(asked)).unwrap();
        self.poll()
    }

    fn done(&self, handed: &Value) {
        self.rpc(protocol::COMPLETE, json!({ "session": self.session, "turn_id": handed["turn_id"] }));
    }

    /// One turn, asked so, taken by the harness and answered: what the harness was handed.
    fn turn(&self, text: &str, asked: Origin) -> Value {
        let handed = self.take(text, asked);
        self.done(&handed);
        handed
    }

    fn named(&self, token: &str) -> Option<(Origin, bool)> {
        self.host.bearer(token).map(|b| (b.origin, b.retired))
    }
}

fn token(handed: &Value) -> String {
    handed["agent_token"].as_str().unwrap_or_else(|| panic!("{handed}")).to_string()
}

#[test]
fn a_person_who_types_keeps_one_token_for_a_hundred_turns_whoever_else_sends() {
    let desk = Desk::new();
    let first = desk.turn("hello", Pressed);
    for n in 0..100 {
        // A program's message, and the commands the harness answers itself, come between.
        let asked = if n % 7 == 0 { Program } else { Pressed };
        if n % 10 == 0 {
            assert_eq!(token(&desk.turn("/new", Heard)), token(&first));
        }
        let next = desk.turn("and more", asked);
        assert_eq!(token(&next), token(&first));
        assert!(next.get("rekeyed").is_none(), "the wire is as it was");
    }
    assert_eq!(desk.named(&token(&first)), Some((Program, false)), "the stricter of the two, and no gate asks which");
    assert_eq!(desk.host.lock().attached["mind"].agents["main"].keys.all().count(), 1);
    assert!(desk.book.asked_to_keep.lock().unwrap().is_empty(), "nothing is written for it");
}

/// A late call is the request's it was made for, or a stricter one's that came after it, and never
/// looser than either.
#[test]
fn a_retired_token_is_never_looser_than_what_came_after_it() {
    for (first, second, late) in [
        (Heard, Pressed, Heard),
        (Pressed, Heard, Heard),
        (Pressed, Phone, Phone),
        (Program, Phone, Phone),
        (Phone, Program, Phone),
        (Heard, Phone, Phone),
        (Phone, Heard, Phone),
    ] {
        let desk = Desk::new();
        let one = desk.turn("first", first);
        let two = desk.take("second", second);
        assert_ne!(token(&one), token(&two));
        assert_eq!(two["rekeyed"], true);
        assert_eq!(desk.named(&token(&one)), Some((late, true)), "{first:?} then {second:?}");
        assert_eq!(desk.named(&token(&two)), Some((second, false)));
        let digest = |t: &str| format!("digest of {t}");
        let asked = desk.host.bearer_by_digest(&digest(&token(&one)), digest).unwrap();
        assert_eq!((asked.agent, asked.origin, asked.retired), (desk.main(), late, true), "a door outside the shell hears the same");
        // The second turn ends, and a typed one after it gives nothing back.
        desk.done(&two);
        desk.turn("typed", Pressed);
        assert_eq!(desk.named(&token(&one)), Some((late, true)));
    }
}

/// A turn that waits behind another one is keyed when it is handed over, not when it was asked.
#[test]
fn a_queued_turn_is_given_its_own_token_when_it_begins() {
    let desk = Desk::new();
    let one = desk.take("typed", Pressed);
    for asked in [Heard, Pressed, Pressed] {
        desk.host.send_to(&desk.main(), Turn::new("queued").asked(asked)).unwrap();
    }
    assert!(desk.poll().get("turn_id").is_none(), "one at a time");
    assert_eq!(desk.named(&token(&one)), Some((Pressed, false)), "waiting changes nothing");
    desk.done(&one);
    let two = desk.poll();
    assert_eq!(desk.named(&token(&two)), Some((Heard, false)));
    desk.done(&two);
    let three = desk.poll();
    assert_eq!(desk.named(&token(&three)), Some((Pressed, false)));
    assert_ne!(token(&three), token(&one), "a retired token is never used again");
    desk.done(&three);
    assert_eq!(token(&desk.poll()), token(&three));
}

#[test]
fn after_thirty_two_more_a_retired_token_names_nobody() {
    let desk = Desk::new();
    let first = token(&desk.turn("first", Heard));
    for n in 0..RETIRED_MOST {
        desk.turn("next", if n % 2 == 0 { Pressed } else { Heard });
        assert_eq!(desk.named(&first), Some((Heard, true)), "{n}");
    }
    desk.turn("one more", Pressed);
    assert_eq!(desk.host.bearer(&first), None, "as one this desktop never made");
}

/// The harness lost the connection and shows the token of an earlier request.
#[test]
fn a_harness_that_comes_back_with_a_retired_token_makes_nothing_of_it_current() {
    let mut desk = Desk::new();
    let typed = token(&desk.turn("typed", Pressed));
    let heard = token(&desk.turn("spoken", Heard));
    desk.back(json!({ "conversation": "main", "agent_token": typed }));
    assert_eq!(desk.named(&typed), Some((Heard, true)));
    assert_eq!(desk.named(&heard), Some((Heard, false)));
    let next = desk.turn("spoken again", Heard);
    assert_eq!((token(&next), &next["rekeyed"]), (heard, &json!(true)), "and it is told to take the current one");
    // And shown by another conversation it is nobody's to take.
    let other = json!({ "id": "hermes", "name": "Hermes", "resume": [{ "conversation": "main", "agent_token": typed }] });
    let reply = desk.host.handle(protocol::ATTACH, &other).unwrap();
    assert_eq!(reply["refused"][0]["why"], "that token is held by another agent");
}

/// A typed chat goes on over a restart of the shell under the token it has, with nothing new for it.
#[test]
fn a_typed_chat_keeps_its_token_over_a_restart_of_the_shell() {
    let old = Desk::new();
    let typed = token(&old.turn("typed", Pressed));
    let mut desk = Desk::with(old.book.clone(), json!({ "id": "other", "name": "Other" }));
    desk.back(json!({ "conversation": "main", "agent_token": typed, "turn_id": 3, "prompt": "go on" }));
    assert_eq!(desk.named(&typed), Some((Program, false)), "nothing extra is asked of it");
    desk.rpc(protocol::COMPLETE, json!({ "session": desk.session, "turn_id": 1 }));
    let next = desk.turn("typed", Pressed);
    assert_eq!(token(&next), typed);
    assert!(next.get("rekeyed").is_none(), "so the mind is not made again");
}

/// And a heard one stays heard, whatever the harness says with it.
#[test]
fn a_strict_token_stays_what_it_was_over_a_restart_of_the_shell() {
    for (asked, kept) in [(Heard, Heard), (Phone, Phone)] {
        let old = Desk::new();
        let typed = token(&old.turn("typed", Pressed));
        let strict = token(&old.turn("not typed", asked));
        for shown in [&typed, &strict] {
            let mut desk = Desk::with(old.book.clone(), json!({ "id": "other", "name": "Other" }));
            desk.back(json!({ "conversation": "main", "agent_token": shown, "asked": "pressed", "origin": "pressed" }));
            assert_eq!(desk.named(shown), Some((kept, false)), "the typed one was there during the other");
            let next = desk.turn("typed", Pressed);
            assert_eq!(next["rekeyed"], true);
            assert_eq!(desk.named(&token(&next)), Some((Pressed, false)));
            assert_eq!(desk.named(shown), Some((kept, true)));
        }
    }
}

/// With nobody to ask what was kept, a token that comes back counts as heard.
#[test]
fn a_host_with_no_witness_vouches_for_nothing() {
    let host = Host::new(vec![]);
    let shown = "a".repeat(TOKEN_HEX_LEN);
    host.handle(protocol::ATTACH, &json!({ "id": "pi", "name": "Pi", "resume": [{ "conversation": "main", "agent_token": shown }] })).unwrap();
    assert_eq!(host.bearer(&shown).unwrap().origin, Heard);
    assert_eq!(host.send_to(&host.ensure_main("pi").unwrap(), Turn::new("spoken")).unwrap_err(), HEARD_NOT_TAKEN);
}

/// An agent that was stopped and made again is another one: the old tokens, all of them, are gone.
#[test]
fn a_stop_ends_the_retired_tokens_and_what_was_kept_of_them() {
    let desk = Desk::new();
    let typed = token(&desk.turn("typed", Pressed));
    let heard = token(&desk.turn("spoken", Heard));
    assert_eq!(desk.book.kept.lock().unwrap().len(), 1);
    assert!(desk.host.stop_agent(&desk.main()));
    assert!(desk.book.kept.lock().unwrap().is_empty());
    let again = desk.turn("typed", Pressed);
    assert!(desk.host.bearer(&typed).is_none() && desk.host.bearer(&heard).is_none());
    assert!(again.get("rekeyed").is_none(), "a new agent, not a new token of the old one");
}

/// What the shell keeps of a token is kept before the harness has it, for a first turn too, and a
/// turn whose token cannot be kept is refused.
#[test]
fn a_strict_token_is_kept_before_it_is_handed_out_or_the_turn_is_refused() {
    let desk = Desk::new();
    let send = |asked: Origin| {
        let answer = desk.host.send_to(&desk.main(), Turn::new("x").asked(asked)).unwrap();
        (answer, desk.poll())
    };
    desk.book.full.store(true, Ordering::SeqCst);
    let (answer, poll) = send(Heard);
    assert!(poll.get("turn_id").is_none());
    assert!(matches!(answer.recv(), Ok(crate::Chunk::Failed(why)) if why == NOT_KEPT));
    let (_, typed) = send(Pressed);
    let typed = (token(&typed), desk.done(&typed)).0;
    assert!(send(Heard).1.get("turn_id").is_none(), "nor in the middle of a chat");
    assert_eq!(desk.named(&typed), Some((Pressed, false)), "and nothing changed");
    desk.book.full.store(false, Ordering::SeqCst);
    let (_, heard) = send(Heard);
    let last = desk.book.asked_to_keep.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, (desk.main(), vec![(token(&heard), Heard), (typed, Heard)]), "all it answers to, as it is judged from now on");
}

/// Who may be given what was heard or came from a phone: the kernel's word on the account, the mind's
/// own that it has no shell, and a token for each conversation.
#[test]
fn only_a_mind_held_whole_takes_a_heard_or_a_phones_turn() {
    let hello = |changes: Value| {
        let mut hello = the_mind();
        hello.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        hello
    };
    let silent = json!({ "id": "pi", "name": "Pi", "conversations": true });
    for (attach, uid, takes) in [
        (the_mind(), Some(MIND), true),
        (the_mind(), Some(1000), false),
        (the_mind(), None, false),
        (silent, Some(MIND), false),
        (hello(json!({ "no_shell_of_its_own": false })), Some(MIND), false),
        (hello(json!({ "id": "hermes", "gateway": true })), Some(MIND), false),
    ] {
        let host = Host::new(vec![]).with_witness(Arc::new(Book::default())).with_liveness(|_| true);
        let session = host.handle_from(protocol::ATTACH, &attach, Some(99), uid).unwrap()["session"].clone();
        let agent = host.ensure_main(attach["id"].as_str().unwrap()).unwrap();
        for (asked, why) in [(Heard, HEARD_NOT_TAKEN), (Phone, PHONE_NOT_TAKEN)] {
            let sent = host.send_to(&agent, Turn::new("x").asked(asked));
            assert_eq!(sent.as_ref().err().map(String::as_str), (!takes).then_some(why), "{attach} {uid:?}");
        }
        for asked in [Pressed, Program] {
            assert!(host.send_to(&agent, Turn::new("x").asked(asked)).is_ok());
        }
        let first = host.handle_from(protocol::POLL, &json!({ "session": session }), Some(99), uid).unwrap();
        assert_eq!(host.bearer(&token(&first)).unwrap().origin, if takes { Heard } else { Pressed }, "a refused turn was never queued");
    }
}

#[test]
fn a_token_that_is_out_never_gets_looser() {
    let asked = |origin: Origin| Asked { origin, voice: false };
    let mut keys = Keys::fresh("a".into());
    keys.begin(asked(Heard), None);
    keys.begin(asked(Pressed), None);
    assert_eq!((keys.now(), keys.asked().origin), ("a", Heard));
    keys.begin(asked(Heard), Some("b".into()));
    assert_eq!((keys.now(), keys.all().count()), ("a", 1), "nothing is retired for a turn of the same kind");
    keys.begin(asked(Pressed), Some("b".into()));
    assert_eq!((keys.now(), keys.asked().origin), ("b", Pressed));
    assert_eq!(keys.find(|t| t == "a"), Some((asked(Heard), true)));
}

/// `heard` is also what nobody can vouch for. Only what was really said is called that.
#[test]
fn a_token_says_whether_it_was_a_voice() {
    let desk = Desk::new();
    let typed = token(&desk.turn("typed", Pressed));
    let _answer = desk.host.send_to(&desk.main(), Turn::new("said").asked(Asked { origin: Heard, voice: true })).unwrap();
    let said = token(&desk.poll());
    let voice = |token: &str| desk.host.bearer(token).map(|b| (b.origin, b.voice)).unwrap();
    assert_eq!((voice(&said), voice(&typed)), ((Heard, true), (Heard, false)));
}

#[test]
fn how_a_turn_was_asked_is_a_phones_or_nothings_before_what_is_said_of_it() {
    let away = protocol::Origin { remote: true, channel: "telegram".into(), ..protocol::Origin::desk() };
    assert_eq!(Turn::typed("hello").with_origin(away).witness().origin, Phone);
    assert_eq!(Turn::new("no word of it").witness().origin, Heard);
    assert_eq!(Turn::new("/new").witness().origin, Program, "it reaches no mind");
}
