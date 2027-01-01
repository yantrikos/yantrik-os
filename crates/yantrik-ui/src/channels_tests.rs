//! A phone's messages against a real host, the real router and a mind that answers by a script.
//! Telegram is a list of what was sent to it.
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use yantrik_chat::model::*;
use yantrik_chat::provider::{ChatError, Outbound, ProviderCapabilities};
use yantrik_chat::router::{Channel, ChatRouter};
use yantrik_harness::protocol;

use super::*;
use crate::agents::AgentId;

const PERSON: &str = "42";

/// What the mind does in a turn, in order. It says at its end what it read, unless told not to.
#[derive(Clone)]
enum Do {
    Say(&'static str),
    Read(Value),
    /// Its bridge marks a read, as `taint_mark` does.
    Mark(&'static str),
    SayNothingOfReads,
    /// Wait until the test lets it go on.
    Wait,
    /// The turn ends in a failure.
    Fail,
}
use Do::*;

/// Keeps what is sent, in the messages Telegram takes it in, and lets a test do something right after the first.
struct Sent(Arc<Mutex<Vec<String>>>, Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>);

impl Outbound for Sent {
    fn send(&self, to: &ConversationRef, message: &OutboundMessage) -> Result<SendReceipt, ChatError> {
        if let OutboundContent::Text(text) = &message.content {
            self.0.lock().unwrap().push(format!("{}: {text}", to.id));
        }
        if let Some(then) = self.1.lock().unwrap().take() {
            then();
        }
        Ok(SendReceipt { message: MessageRef { provider: "telegram".into(), id: "1".into() }, timestamp_ms: 0 })
    }

    fn pieces(&self, text: &str) -> Vec<String> {
        yantrik_chat::providers::telegram_text::messages(text)
    }
}

/// A desktop that is open, not private, and has nothing to start.
const AT_EASE: Desktop = Desktop { private: || false, locked: || false, ready: |_, _| {}, notify: |_| {} };

/// The desk with one mind, and a phone. `who` names the channel, so that no test meets another's chats.
struct Desk {
    host: Host,
    router: ChatRouter,
    provider: &'static str,
    sent: Arc<Mutex<Vec<String>>>,
    after_first: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>,
    turns: Receiver<Value>,
    go_on: std::sync::mpsc::Sender<()>,
    messages: std::cell::Cell<u32>,
    _file: tempfile::TempDir,
}

impl Desk {
    /// `id`: the mind's. `script`: what it does in its first turn, its second, and so on.
    fn new(provider: &'static str, id: &str, script: Vec<Vec<Do>>) -> Desk {
        Desk::with(provider, id, script, AT_EASE)
    }

    fn with(provider: &'static str, id: &str, script: Vec<Vec<Do>>, desktop: Desktop) -> Desk {
        let file = tempfile::tempdir().unwrap();
        let witness = crate::asked_kept::Kept::at(file.path().join("asked.json"), |_| true);
        let host = crate::agents::durable::install(Host::new(vec![]), file.path().join("inputs")).with_witness(Arc::new(witness));
        let hello = json!({ "id": id, "name": "The Mind", "conversations": true, "no_shell_of_its_own": true });
        let call = move |host: &Host, method: &str, params: Value| host.handle_from(method, &params, Some(std::process::id()), Some(1));
        let session = call(&host, protocol::ATTACH, hello).unwrap()["session"].clone();
        host.set_active(id).unwrap();

        let (took, turns) = channel();
        let (go_on, wait) = channel();
        let mind = host.clone();
        std::thread::spawn(move || {
            let mut script = script.into_iter();
            loop {
                let Ok(turn) = call(&mind, protocol::POLL, json!({ "session": session })) else { return };
                if !turn["turn_id"].is_number() {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                let agent = AgentId::new("mind", turn["conversation"].as_str().unwrap());
                let with = |extra: Value| {
                    let mut params = json!({ "session": session, "turn_id": turn["turn_id"] });
                    params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                    params
                };
                if took.send(turn.clone()).is_err() {
                    return;
                }
                let (mut reads, mut tells, mut fails) = (Vec::new(), true, false);
                for what in script.next().unwrap_or_else(|| vec![Say("ok")]) {
                    match what {
                        Say(words) => drop(call(&mind, protocol::CHUNK, with(json!({ "delta": words })))),
                        Read(read) => reads.push(read),
                        Mark(name) => crate::seat::note_own(&agent, Some(name), Some(name), crate::voice_kind::of_an_agent(name, None)),
                        SayNothingOfReads => tells = false,
                        Fail => fails = true,
                        Wait => drop(wait.recv_timeout(Duration::from_secs(20))),
                    }
                }
                if fails {
                    let _ = call(&mind, protocol::FAIL, with(json!({ "error": "/home/ada/.config broke" })));
                    continue;
                }
                if tells {
                    let _ = call(&mind, yantrik_harness::event::EVENT, with(json!({ "event": { "kind": "reads", "reads": reads } })));
                }
                let _ = call(&mind, protocol::COMPLETE, with(json!({})));
            }
        });

        let mut router = ChatRouter::new(Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())));
        let sent: Arc<Mutex<Vec<String>>> = Arc::default();
        let after_first: Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>> = Arc::default();
        let channel = Channel { capabilities: ProviderCapabilities::minimal(), outbound: Some(Arc::new(Sent(sent.clone(), after_first.clone()))) };
        router.channels().lock().unwrap().insert(provider.into(), channel);
        router.set_people([(provider.to_string(), PERSON.to_string())]);
        let asked = host.clone();
        router.set_ai_callback(Box::new(move |text, _, policy, asker, outbox| from_phone_on(&asked, desktop, text, policy.max_reply_length, asker, outbox)));
        Desk { host, router, provider, sent, after_first, turns, go_on, messages: Default::default(), _file: file }
    }

    fn send(&self, from: &str, content: MessageContent) {
        let n = self.messages.get() + 1;
        self.messages.set(n);
        let message = InboundMessage {
            event_id: n.to_string(),
            conversation: ConversationRef::direct(self.provider, from),
            message: MessageRef { provider: self.provider.into(), id: n.to_string() },
            sender: ActorRef { id: from.into(), display_name: "Ada".into(), is_bot: false },
            timestamp_ms: 0,
            content,
            reply_to: None,
            mentions_ai: false,
            raw: None,
        };
        self.router.inbound_sender().send((self.provider.into(), InboundEvent::Message(message))).unwrap();
        self.router.process_pending();
    }

    fn write(&self, text: &str) {
        self.send(PERSON, MessageContent::Text { text: text.into() });
    }

    /// The turn the mind was given next.
    fn turn(&self) -> Value {
        self.turns.recv_timeout(Duration::from_secs(20)).expect("the mind was asked")
    }

    fn nobody_was_asked(&self) {
        assert!(self.turns.recv_timeout(Duration::from_millis(150)).is_err(), "a turn began");
    }

    /// Everything the phone was sent, once it is `n` messages.
    fn heard(&self, n: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(20);
        while self.sent.lock().unwrap().len() < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.sent.lock().unwrap().iter().map(|s| s.strip_prefix("42: ").expect("to the person").to_string()).collect()
    }

    /// What the last message to the phone was.
    fn last(&self, n: usize) -> String {
        let heard = self.heard(n);
        assert_eq!(heard.len(), n, "{heard:?}");
        heard[n - 1].clone()
    }
}

fn conversation(turn: &Value) -> AgentId {
    AgentId::new("mind", turn["conversation"].as_str().unwrap())
}

/// What the mind said in an agent's pane.
fn words_of(agent: &crate::agents::model::Agent) -> String {
    use crate::agents::model::Item;
    agent.turns.iter().flat_map(|t| &t.items).filter_map(|i| match i { Item::Text(text) => Some(text.text()), _ => None }).collect()
}

fn read(name: &str) -> Do {
    Read(json!({ "name": name }))
}

#[test]
fn the_mind_is_asked_in_a_chat_of_the_phones_own_and_answers_there() {
    let desk = Desk::new("t-own", "mind", vec![vec![Say("At nine: "), Say("the dentist.")], vec![Say("Nothing else.")]]);
    desk.write("what is on today?");
    let first = desk.turn();
    assert_ne!(first["conversation"], "main", "never the chat on the desk");
    assert_eq!(first["text"], "what is on today?", "the words alone");
    assert_eq!((&first["origin"]["remote"], &first["origin"]["trust"]), (&json!(true), &json!("provider-readable")));
    let context: Value = serde_json::from_str(first["context"].as_str().unwrap()).unwrap();
    let note = context["notes"][0].as_str().unwrap();
    assert!(note.starts_with("It is ") && note.contains("the days ahead") && !note.contains("open"), "{note}");
    assert_eq!(desk.last(1), "At nine: the dentist.");
    desk.write("and then?");
    assert_eq!(desk.turn()["conversation"], first["conversation"], "the same chat goes on");
    assert_eq!(desk.last(2), "Nothing else.");
}

/// What a door says to a call of the turn: a real one, held as every door holds it.
#[test]
fn a_call_of_that_turn_reads_and_does_nothing_else() {
    use yantrik_ipc_contracts::action_kind::ActionKind::{self, *};
    use yantrik_ipc_transport::{gate, reach};
    let desk = Desk::new("t-door", "mind", vec![vec![Wait, Say("done")]]);
    desk.write("tidy up my notes");
    let token = desk.turn()["agent_token"].as_str().unwrap().to_string();
    let digest = reach::token_digest(&token);
    let answer = crate::control::reach_answer(&digest, desk.host.bearer_by_digest(&digest, reach::token_digest));
    let held = reach::held_in_reply(&json!({ "result": answer })).unwrap();
    let door = |mode: &str, app: &str, action: &str, grade: &str, kind: Option<ActionKind>| {
        let mut authority = gate::Authority { ceiling: "dangerous".into(), mode: gate::Mode::named(mode), granted: false, asks_above: None };
        authority.held_by(&held);
        gate::decide(&authority.for_action(app, action, kind), app, action, grade, "")
    };
    for mode in ["ask", "auto", "bypass", "bypass_all"] {
        for (app, action, grade) in [("notes", "read_notes", "safe"), ("calendar", "events_between", "safe"), ("shell", "files_find", "safe"), ("shell", "files_look", "standard"), ("shell", "time_in", "safe")] {
            assert!(door(mode, app, action, grade, Some(Read)).is_ok(), "{mode} {app}.{action}");
        }
        for (app, action, grade, kind) in [
            ("notes", "delete_note", "sensitive", Some(Delete)),
            ("email", "send", "sensitive", Some(Send)),
            ("notes", "append", "standard", Some(Change)),
            ("calendar", "add_event", "standard", Some(Make)),
            ("shell", "agent_run", "sensitive", None),
            ("shell", "new_agent", "standard", None),
            ("shell", "request_approval", "safe", None),
            ("email", "open_message", "safe", Some(Read)),
            ("shell", "web_search", "standard", None),
            ("shell", "start_app", "standard", None),
        ] {
            let said = door(mode, app, action, grade, kind).unwrap_err();
            assert!(said.starts_with("PHONE: "), "{mode} {app}.{action}: {said}");
        }
    }
    assert!(held.reach.as_ref().is_some_and(|r| r.ceiling == "standard"), "and no more than that, whatever it is called");
    desk.go_on.send(()).unwrap();
    assert_eq!(desk.last(1), "done");
}

/// The apps are started by the desktop, for a question of the person's that the Mind is given, and before it is.
#[test]
fn the_apps_are_ready_before_the_mind_is_asked_and_for_nobody_else() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    static READY: AtomicUsize = AtomicUsize::new(0);
    let desktop = Desktop {
        ready: |who, locked| {
            assert!(who.1 == PERSON && !locked);
            std::thread::sleep(Duration::from_millis(50));
            READY.fetch_add(1, SeqCst);
        },
        ..AT_EASE
    };
    let other = Desk::with("t-ready-other", "hermes", vec![], desktop);
    other.write("hello");
    other.heard(1);
    let desk = Desk::with("t-ready", "mind", vec![], desktop);
    desk.send("99", MessageContent::Text { text: "what is on tomorrow?".into() });
    desk.write("/start");
    desk.heard(1);
    assert_eq!(READY.load(SeqCst), 0);
    desk.write("what is on tomorrow?");
    desk.turn();
    assert_eq!(READY.load(SeqCst), 1);
}

/// The shell's own reads are published as that, and nothing beside them.
#[test]
fn the_shell_declares_the_reads_of_files_and_the_clock_and_nothing_else() {
    let src = std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap();
    let mut declared = Vec::new();
    for path in src.flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("control") && p.is_file()) {
        let text = std::fs::read_to_string(&path).unwrap();
        for action in text.split("Action::new(").skip(1).filter(|a| a.contains(".kind(ActionKind::")) {
            declared.push(action.split('"').nth(1).unwrap().to_string());
        }
    }
    declared.sort();
    assert_eq!(declared, ["files_find", "files_list", "files_look", "time_in"], "another one that reads needs its handler read, and a line here");
}

#[test]
fn a_stranger_gets_nothing_and_no_turn_begins() {
    let desk = Desk::new("t-stranger", "mind", vec![]);
    for text in ["/start", "what is on today?", "/new"] {
        desk.send("99", MessageContent::Text { text: text.into() });
    }
    desk.nobody_was_asked();
    assert!(desk.heard(0).is_empty());
}

#[test]
fn start_and_help_ask_nobody_and_what_is_no_text_is_said_to_be_none() {
    let desk = Desk::new("t-hello", "mind", vec![]);
    desk.write("/start");
    desk.write(" /Help ");
    assert_eq!(desk.heard(2), [HELLO, HELLO]);
    let media = || MediaRef { provider: "x".into(), id: "f".into(), mime_type: None, size_bytes: None, filename: None };
    for content in [
        MessageContent::Voice { media: media(), duration_ms: None },
        MessageContent::Image { media: media(), caption: Some("what is this?".into()) },
        MessageContent::File { media: media(), caption: None },
        MessageContent::Unsupported { kind: "video_note".into() },
    ] {
        desk.send(PERSON, content);
    }
    assert_eq!(desk.heard(6)[2..], [ONLY_TEXT; 4]);
    desk.nobody_was_asked();
}

#[test]
fn what_was_read_and_may_not_be_said_is_held_back_and_a_new_chat_begins() {
    // Each case: what the mind did, and it always answers the same harmless words.
    let cases: Vec<(&'static str, Vec<Do>)> = vec![
        ("mail, told at the end", vec![read("email.open_message")]),
        ("mail, marked by the bridge", vec![Mark("email.search")]),
        ("a name on no list", vec![read("a_tool_of_tomorrow")]),
        ("a look at the desktop", vec![Read(json!({ "name": "os_describe", "app": "shell" }))]),
        ("a look at nobody knows what", vec![read("os_describe")]),
        ("a note from a chat with mail", vec![read("memory_recall"), read("memory_recall_not_plain")]),
        ("a memory of unknown origin", vec![read("memory_recall"), read("memory_recall_unsure")]),
        ("more than was told", vec![read("more_than_was_told")]),
        ("nothing told at all", vec![SayNothingOfReads]),
    ];
    for (n, (case, mut done)) in cases.into_iter().enumerate() {
        let provider: &'static str = Box::leak(format!("t-held-{n}").into_boxed_str());
        done.push(Say("It is on Tuesday."));
        let desk = Desk::new(provider, "mind", vec![done, vec![Say("Good morning.")]]);
        desk.write("when is it?");
        let first = conversation(&desk.turn());
        assert_eq!(desk.last(1), chat::STAYS, "{case}");
        // It is really there: in the pane of that chat.
        let kept = crate::agents::store().read(|s| s.agent(&first).map(|a| format!("{}: {}", a.meta.title, words_of(a))).unwrap_or_default());
        assert_eq!(kept, "From your phone: It is on Tuesday.", "{case}");
        assert!(!desk.host.agents().iter().any(|a| a.id == first), "{case}: and it has ended");
        desk.write("good morning");
        assert_ne!(conversation(&desk.turn()), first, "{case}");
        assert_eq!(desk.last(2), "Good morning.", "{case}: the new chat has read nothing");
    }
}

#[test]
fn mail_read_in_one_turn_holds_back_the_answer_of_the_next_too() {
    let desk = Desk::new("t-later", "mind", vec![vec![Say("ok")], vec![Say("It says yes.")]]);
    desk.write("hello");
    let agent = conversation(&desk.turn());
    assert_eq!(desk.last(1), "ok");
    crate::seat::note_own(&agent, Some("email.search"), None, crate::voice_kind::of_an_agent("email.search", None));
    desk.write("what does it say?");
    desk.turn();
    assert_eq!(desk.last(2), chat::STAYS);
}

#[test]
fn what_may_be_said_goes_out_unless_a_code_or_a_password_is_in_it() {
    let reads = || vec![read("calendar.events_between"), read("notes.read_notes"), read("shell.files_look"), read("shell.files_find"), read("shell.time_in"), read("memory_recall")];
    let turn = |words| [reads(), vec![Say(words)]].concat();
    for (n, (words, goes)) in [
        ("The note says: bring the blue folder.", true),
        ("Your locker code is 4821.", false),
        ("The password is bluehorse.", false),
        ("Card 4111 1111 1111 1111.", false),
    ].into_iter().enumerate() {
        let desk = Desk::new(Box::leak(format!("t-codes-{n}").into_boxed_str()), "mind", vec![turn(words)]);
        desk.write("what does the note say?");
        desk.turn();
        assert_eq!(desk.last(1), if goes { words } else { chat::STAYS });
    }
}

#[test]
fn the_lines_about_calls_are_not_sent() {
    let desk = Desk::new("t-trail", "mind", vec![vec![Say("\u{2699}\u{fe0f} os_act notes.read_notes: biopsy\n"), Say("You have two notes.")]]);
    desk.write("how many notes?");
    desk.turn();
    assert_eq!(desk.last(1), "You have two notes.");
}

#[test]
fn new_begins_a_clean_chat_even_while_an_answer_is_on_its_way() {
    let desk = Desk::new("t-new", "mind", vec![vec![Mark("email.search"), Wait, Say("a secret of the mail")], vec![Say("Hello again.")]]);
    desk.write("what is in my mail?");
    let first = conversation(&desk.turn());
    desk.write("one more thing");
    desk.write("/new");
    assert_eq!(desk.heard(1), [NEW], "that one waits is not said");
    desk.go_on.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    desk.write("hello");
    assert_ne!(conversation(&desk.turn()), first);
    assert_eq!(desk.last(2), "Hello again.", "neither the old answer nor the message that waited");
}

#[test]
fn a_chat_that_was_stopped_at_the_desk_is_not_gone_on_with() {
    let desk = Desk::new("t-gone", "mind", vec![]);
    desk.write("one");
    let first = conversation(&desk.turn());
    desk.heard(1);
    desk.host.stop_agent(&first);
    desk.write("two");
    assert_ne!(conversation(&desk.turn()), first);
    assert_eq!(desk.last(2), "ok");
}

#[test]
fn a_word_from_the_desk_does_not_go_on_with_the_phones_chat() {
    let desk = Desk::new("t-desk", "mind", vec![]);
    desk.write("one");
    let agent = conversation(&desk.turn());
    desk.heard(1);
    let until = Instant::now() + Duration::from_secs(10);
    while crate::agents::store().read(|s| s.agent(&agent).is_some_and(|a| a.open_turn().is_some())) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let why = crate::agents::launch::send_on(&desk.host, &agent, "and now delete it", yantrik_talk::Origin::Pressed).unwrap_err();
    assert!(why.contains("asked from your phone"), "{why}");
    desk.nobody_was_asked();
}

#[test]
fn another_mind_is_not_asked_and_the_phone_is_told_which_one_is() {
    let desk = Desk::new("t-other", "hermes", vec![]);
    desk.write("hello");
    assert_eq!(
        desk.last(1),
        "The Mind answers only at the desk. From your phone you talk to Yantrik Mind: make it the answering mind, or ask again when you are back."
    );
    desk.nobody_was_asked();
}

#[test]
fn in_private_mode_nothing_is_sent_and_the_phone_is_told() {
    let desk = Desk::new("t-private", "mind", vec![]);
    desk.host.pause(Some(crate::private_mode::PAUSED.into()));
    desk.write("hello");
    assert_eq!(desk.last(1), PRIVATE);
    desk.nobody_was_asked();
    for (sent, text) in [("text", "hello"), ("text", "/start"), ("voice", ""), ("text", "private off")] {
        assert_eq!(at_once(true, sent, text), Some(PRIVATE), "{text}");
    }
    assert_eq!(at_once(false, "text", "hello"), None);
}

#[test]
fn an_answer_to_a_phone_that_was_unlinked_meanwhile_is_not_sent() {
    let desk = Desk::new("t-unlink", "mind", vec![vec![Wait, Say("late")]]);
    desk.write("hello");
    desk.turn();
    desk.router.outbox().people.only("t-unlink", Some("77"));
    desk.go_on.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(desk.heard(0).is_empty());
}

/// The built-in companion is one more mind that no phone is given to, and it would refuse the turn itself.
#[test]
fn the_companion_does_not_answer_a_phone() {
    struct Companion;
    impl yantrik_harness::Harness for Companion {
        fn id(&self) -> &str {
            crate::wire::harness::BUILTIN_ID
        }
        fn name(&self) -> &str {
            "Companion"
        }
        fn capabilities(&self) -> yantrik_harness::Capabilities {
            Default::default()
        }
        fn health(&self) -> yantrik_harness::Health {
            yantrik_harness::Health::Ready
        }
        fn send(&self, _: Turn) -> yantrik_harness::Answer {
            panic!("it was asked")
        }
    }
    let asker = Asker {
        provider: "t-companion".into(),
        sender_name: "Ada".into(),
        sender_id: PERSON.into(),
        sent: "text",
        carries: vec![],
        link: 1,
        conversation: ConversationRef::direct("t-companion", PERSON),
    };
    let message = Message { text: "what is in my mail?".into(), asker };
    let said = answer(&Host::new(vec![Arc::new(Companion)]), AT_EASE, &message).err().unwrap().unwrap();
    assert!(said.ends_with("From your phone you talk to Yantrik Mind: make it the answering mind, or ask again when you are back."), "{said}");
}

#[test]
fn what_is_passed_on_is_answered_once_and_never_read() {
    let desk = Desk::new("t-passed-on", "mind", vec![]);
    for _ in 0..3 {
        desk.send(PERSON, MessageContent::Forwarded);
    }
    desk.nobody_was_asked();
    assert_eq!(desk.heard(1), [ONLY_YOURS], "one sentence for the three");
    desk.write("good morning");
    desk.turn();
    desk.heard(2);
    desk.send(PERSON, MessageContent::Forwarded);
    assert_eq!(desk.heard(3)[2], ONLY_YOURS);
    desk.send("99", MessageContent::Forwarded);
    assert_eq!(desk.heard(3).len(), 3, "and nothing to a stranger");
}

#[test]
fn a_turn_that_fails_or_is_stopped_sends_none_of_its_words() {
    let desk = Desk::new("t-fails", "mind", vec![vec![Say("The dentist is at "), Fail], vec![Say("The dentist is at "), Wait], vec![Say(" ")]]);
    desk.write("when?");
    desk.turn();
    assert_eq!(desk.last(1), FAILED, "neither the half of it nor why");
    desk.write("when?");
    let agent = conversation(&desk.turn());
    desk.host.stop_agent(&agent);
    assert_eq!(desk.last(2), FAILED, "stopped at the desk");
    desk.go_on.send(()).unwrap();
    desk.write("and now?");
    desk.turn();
    assert_eq!(desk.last(3), FAILED, "an answer with no words");
}

/// An answer of three messages, and what happens after the first of them.
fn in_the_middle(provider: &'static str, desktop: Desktop, happens: impl FnOnce(&Desk, AgentId) -> Box<dyn FnOnce() + Send>) -> Vec<String> {
    let long: &'static str = Box::leak("A line of the answer.\n".repeat(500).into_boxed_str());
    let desk = Desk::with(provider, "mind", vec![vec![Say(long), Wait]], desktop);
    desk.write("tell me all");
    let agent = conversation(&desk.turn());
    *desk.after_first.lock().unwrap() = Some(happens(&desk, agent));
    desk.go_on.send(()).unwrap();
    desk.heard(1);
    std::thread::sleep(Duration::from_millis(300));
    let heard = desk.heard(1);
    assert!(heard[0].starts_with("A line of the answer.") && heard.iter().skip(1).all(|m| !m.contains("A line")), "one of three went: {heard:?}");
    heard[1..].to_vec()
}

#[test]
fn before_each_message_it_is_asked_again_whether_it_may_go() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    static PRIVATE_IS_ON: AtomicBool = AtomicBool::new(false);
    let private = Desktop { private: || PRIVATE_IS_ON.load(SeqCst), ..AT_EASE };
    assert_eq!(in_the_middle("t-mid-private", private, |_, _| Box::new(|| PRIVATE_IS_ON.store(true, SeqCst))), [PRIVATE_NOW]);

    let unlinked = in_the_middle("t-mid-unlink", AT_EASE, |desk, _| {
        let people = desk.router.outbox().people;
        Box::new(move || people.only("t-mid-unlink", None))
    });
    assert!(unlinked.is_empty(), "{unlinked:?}");

    let marked = in_the_middle("t-mid-mark", AT_EASE, |_, agent| {
        Box::new(move || crate::seat::note_own(&agent, Some("email.search"), None, crate::voice_kind::of_an_agent("email.search", None)))
    });
    assert_eq!(marked, [chat::STAYS], "a mark that came late");

    let ended = in_the_middle("t-mid-new", AT_EASE, |desk, _| {
        let host = desk.host.clone();
        Box::new(move || chat::end(&host, &("t-mid-new".into(), PERSON.into()), "a new chat"))
    });
    assert!(ended.is_empty(), "{ended:?}");
}

#[test]
fn whoever_is_linked_again_is_not_answered_what_was_asked_before() {
    let desk = Desk::new("t-relink", "mind", vec![vec![Wait, Say("late")]]);
    desk.write("hello");
    desk.turn();
    let people = desk.router.outbox().people;
    people.only("t-relink", None);
    people.only("t-relink", Some(PERSON));
    desk.go_on.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(desk.heard(0).is_empty());
}

const LOCKED_DESK: Desktop = Desktop { locked: || true, ..AT_EASE };

#[test]
fn under_the_lock_the_mind_is_told_what_is_shut_and_a_door_answers_only_for_what_is_open() {
    use yantrik_ipc_transport::reach;
    let desk = Desk::with("t-locked", "mind", vec![vec![Wait, Say("ok")], vec![Wait, Say("ok")]], LOCKED_DESK);
    let who = ("t-locked".to_string(), PERSON.to_string());
    // What the shell answers a door about the turn's token, while the screen is locked.
    let asks = |turn: &Value| {
        let digest = reach::token_digest(turn["agent_token"].as_str().unwrap());
        crate::control::reach_answer_locked(desk.host.bearer_by_digest(&digest, reach::token_digest))
    };
    desk.write("what is on tomorrow?");
    let turn = desk.turn();
    let shut = &turn["origin"]["locked"]["shut"];
    assert_eq!((shut.as_object().unwrap().len(), &shut["memory"]), (6, &json!(lock::sentence("memory"))));
    assert_eq!(asks(&turn).unwrap_err(), crate::control::LOCKED_REFUSAL, "nothing is open, so no door answers");
    desk.go_on.send(()).unwrap();
    desk.heard(1);

    lock::set(&who, lock::WhileLocked::default().with("calendar", true).unwrap());
    desk.write("and now?");
    let turn = desk.turn();
    assert_eq!(turn["origin"]["locked"]["open"], json!(["calendar", "clock"]));
    let held = reach::held_in_reply(&json!({ "result": asks(&turn).unwrap() })).unwrap();
    assert_eq!(held.origin, Some(yantrik_talk::Origin::Phone), "and it only reads");
    let may = |app: &str, action: &str, grade: &str| reach::within(held.reach.as_ref().unwrap(), app, action, grade, &json!({})).is_ok();
    assert!(may("calendar", "events_between", "safe"));
    for (app, action) in [("notes", "read_notes"), ("shell", "files_look"), ("email", "open_message"), ("weather", "anything"), ("shell", "start_app")] {
        assert!(!may(app, action, "safe"), "{app}.{action}");
    }
    // In the middle of the turn: a switch turned off and an Unlink count for the very next call.
    lock::set(&who, lock::WhileLocked::default());
    assert!(asks(&turn).is_err(), "turned off");
    lock::set(&who, lock::WhileLocked::default().with("calendar", true).unwrap());
    assert!(asks(&turn).is_ok());
    lock::forget(&who);
    assert!(asks(&turn).is_err(), "unlinked");
    lock::set(&who, lock::WhileLocked::default().with("calendar", true).unwrap());
    desk.go_on.send(()).unwrap();
    desk.heard(2);
    // The hold is let go before the answer is sent.
    assert!(asks(&turn).is_err(), "the turn has ended, and with it what it opened");

    // No other token gets past the lock, the same mind's at the desk neither.
    let agent = desk.host.start_agent("mind").unwrap();
    let digest = desk.host.with_agent_token(&agent, reach::token_digest).unwrap();
    let bearer = desk.host.bearer_by_digest(&digest, reach::token_digest);
    assert!(bearer.is_some());
    assert!(crate::control::reach_answer_locked(bearer).is_err() && crate::control::reach_answer_locked(None).is_err());
    lock::forget(&who);
}

#[test]
fn an_answer_about_what_is_shut_is_the_one_sentence_though_it_was_read() {
    for (n, (done, said)) in [(read("notes.read_notes"), lock::sentence("notes")), (read("calendar.events_between"), lock::sentence("calendar"))].into_iter().enumerate() {
        let provider: &'static str = Box::leak(format!("t-shut-{n}").into_boxed_str());
        let script = || vec![vec![done.clone(), Say("It is on Tuesday.")], vec![Say("Good morning.")]];
        let desk = Desk::with(provider, "mind", script(), LOCKED_DESK);
        desk.write("when is it?");
        desk.turn();
        assert_eq!(desk.last(1), said);
        desk.write("good morning");
        desk.turn();
        assert_eq!(desk.last(2), "Good morning.", "what reads nothing is answered under the lock too");
    }
}

/// Two of the shell's own actions pass the lock for the turn of a linked account, and only for it.
#[test]
fn under_the_lock_a_recall_can_be_marked_and_the_clock_asked_and_nothing_else_of_the_shell() {
    use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
    use yantrik_app_runtime::control::{AgentTokenScope, Caller, CallerScope};
    let _held = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let desk = Desk::with("t-lets", "mind", vec![vec![Wait, Say("ok")]], LOCKED_DESK);
    install_resolver(Arc::new(yantrik_agent_terminal::HostTokens::new(desk.host.clone())));
    let _who = CallerScope::enter(Some(Caller { pid: std::process::id() as i32, uid: crate::control_approvals::own_uid(), gid: 0, the_mind: false }));
    let who = ("t-lets".to_string(), PERSON.to_string());
    desk.write("who has the spare key?");
    let turn = desk.turn();
    let agent = conversation(&turn);
    let token = AgentTokenScope::enter(turn["agent_token"].as_str().map(str::to_string));
    let passes = || ["time_in", "taint_mark", "taint_scope", "files_find", "files_look", "start_app", "open_app", "show_agent"].into_iter().filter(|a| lock::lets(a)).collect::<Vec<_>>();
    assert!(passes().is_empty(), "nobody is linked");
    lock::set(&who, lock::WhileLocked::default());
    assert_eq!(passes(), ["time_in"]);
    assert!(!lock::recall_is_open(&agent, true) && lock::recall_is_open(&agent, false));
    lock::set(&who, lock::WhileLocked::default().with("memory", true).unwrap());
    assert_eq!(passes(), ["time_in", "taint_mark"]);
    assert!(lock::recall_is_open(&agent, true));
    // The mark is kept for this very chat, and the Mind is answered so: then it may give the recall out.
    let kept = crate::control_taint_scope::mark_read(Some("memory_recall"), None).unwrap();
    assert_eq!((&kept["follows"], &kept["inherited"]["read"]), (&json!(false), &json!(["memory_recall"])));
    assert!(crate::seat::may_leave(&agent));
    drop(token);
    assert!(passes().is_empty(), "a call with no token");
    let main = desk.host.start_agent("mind").unwrap();
    let other = desk.host.with_agent_token(&main, str::to_string);
    let _other = AgentTokenScope::enter(other);
    assert!(passes().is_empty(), "the same mind, not asked from the phone");
    desk.go_on.send(()).unwrap();
    desk.heard(1);
    lock::forget(&who);
}

#[test]
fn five_messages_are_kept_in_order_and_the_sixth_is_turned_away() {
    let desk = Desk::new("t-five", "mind", vec![vec![Wait, Say("one")], vec![Say("two")], vec![Say("three")], vec![Say("four")], vec![Say("five")]]);
    for text in ["1", "2", "3", "4", "5", "6"] {
        desk.write(text);
    }
    assert_eq!(desk.heard(1), [TOO_MANY], "one sentence, for the sixth");
    desk.go_on.send(()).unwrap();
    let asked: Vec<String> = (0..5).map(|_| desk.turn()["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(asked, ["1", "2", "3", "4", "5"]);
    assert_eq!(desk.heard(6)[1..], ["one", "two", "three", "four", "five"]);
    desk.nobody_was_asked();
}

#[test]
fn an_answer_that_waits_here_is_said_at_the_desktop_with_the_question_and_never_the_answer() {
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let notify: fn(Notification) = |n| TOLD.lock().unwrap().push(format!("{n:?}"));
    let desk = Desk::with("t-waits", "mind", vec![vec![read("email.search"), Say("The mail says Tuesday.")], vec![Say("ok")]], Desktop { notify, ..AT_EASE });
    desk.write("what does the mail say?");
    let agent = conversation(&desk.turn());
    assert_eq!(desk.last(1), chat::STAYS);
    desk.write("hello");
    desk.turn();
    desk.heard(2);
    let told = TOLD.lock().unwrap().clone();
    assert_eq!(told.len(), 1, "and nothing of an answer that went out: {told:?}");
    for part in ["An answer to your phone waits here", "what does the mail say?", "show_agent", &agent.0] {
        assert!(told[0].contains(part), "{part}: {}", told[0]);
    }
    assert!(!told[0].contains("Tuesday"), "{}", told[0]);
    // And what its button opens is called so, in History too.
    crate::agents::store().read(|s| {
        assert!(chat::is_one(&s.agent(&agent).unwrap().meta));
        let history = crate::wire::agents_workroom::compose(s, &[], &[], &[], &[], 0).history;
        let row = history.iter().find(|row| row.key.starts_with(&agent.0)).unwrap();
        assert_eq!(row.task, "From your phone \u{b7} what does the mail say?");
    });
    // What the lock shuts is not to be found here, so nothing is said.
    let notify: fn(Notification) = |_| panic!("there is nothing to find");
    let locked = Desk::with("t-waits-not", "mind", vec![vec![read("notes.read_notes"), Say("Tuesday.")]], Desktop { notify, ..LOCKED_DESK });
    locked.write("when?");
    locked.turn();
    assert_eq!(locked.last(1), lock::sentence("notes"));
}

#[test]
fn who_wrote_while_nobody_listened_is_told_so_and_not_in_private_mode() {
    let desk = Desk::new("t-missed", "mind", vec![]);
    desk.send(PERSON, MessageContent::Missed);
    desk.send("99", MessageContent::Missed);
    assert_eq!(desk.heard(1), [MISSED]);
    let private = Desk::with("t-missed-private", "mind", vec![], Desktop { private: || true, ..AT_EASE });
    private.send(PERSON, MessageContent::Missed);
    desk.nobody_was_asked();
    private.nobody_was_asked();
    assert!(private.heard(0).is_empty());
}

#[test]
fn only_end_to_end_channels_say_so() {
    assert_eq!(trust_of("signal"), "e2e");
    for readable in ["native", "telegram", "whatsapp", "carrier-pigeon"] {
        assert_eq!(trust_of(readable), "provider-readable", "{readable}");
    }
}
