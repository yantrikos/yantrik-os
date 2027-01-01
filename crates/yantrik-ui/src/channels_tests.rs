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
}
use Do::*;

struct Sent(Arc<Mutex<Vec<String>>>);

impl Outbound for Sent {
    fn send(&self, to: &ConversationRef, message: &OutboundMessage) -> Result<SendReceipt, ChatError> {
        if let OutboundContent::Text(text) = &message.content {
            self.0.lock().unwrap().push(format!("{}: {text}", to.id));
        }
        Ok(SendReceipt { message: MessageRef { provider: "telegram".into(), id: "1".into() }, timestamp_ms: 0 })
    }
}

/// The desk with one mind, and a phone. `who` names the channel, so that no test meets another's chats.
struct Desk {
    host: Host,
    router: ChatRouter,
    provider: &'static str,
    sent: Arc<Mutex<Vec<String>>>,
    turns: Receiver<Value>,
    go_on: std::sync::mpsc::Sender<()>,
    messages: std::cell::Cell<u32>,
    _file: tempfile::TempDir,
}

impl Desk {
    /// `id`: the mind's. `script`: what it does in its first turn, its second, and so on.
    fn new(provider: &'static str, id: &str, script: Vec<Vec<Do>>) -> Desk {
        Desk::with_ready(provider, id, script, || {})
    }

    fn with_ready(provider: &'static str, id: &str, script: Vec<Vec<Do>>, ready: fn()) -> Desk {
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
                let (mut reads, mut tells) = (Vec::new(), true);
                for what in script.next().unwrap_or_else(|| vec![Say("ok")]) {
                    match what {
                        Say(words) => drop(call(&mind, protocol::CHUNK, with(json!({ "delta": words })))),
                        Read(read) => reads.push(read),
                        Mark(name) => crate::seat::note_own(&agent, Some(name), Some(name), crate::voice_kind::of_an_agent(name, None)),
                        SayNothingOfReads => tells = false,
                        Wait => drop(wait.recv_timeout(Duration::from_secs(20))),
                    }
                }
                if tells {
                    let _ = call(&mind, yantrik_harness::event::EVENT, with(json!({ "event": { "kind": "reads", "reads": reads } })));
                }
                let _ = call(&mind, protocol::COMPLETE, with(json!({})));
            }
        });

        let mut router = ChatRouter::new(Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())));
        let sent: Arc<Mutex<Vec<String>>> = Arc::default();
        let channel = Channel { capabilities: ProviderCapabilities::minimal(), outbound: Some(Arc::new(Sent(sent.clone()))) };
        router.channels().lock().unwrap().insert(provider.into(), channel);
        router.set_people([(provider.to_string(), PERSON.to_string())]);
        let asked = host.clone();
        router.set_ai_callback(Box::new(move |text, context, policy, asker, outbox| from_phone_on(&asked, ready, text, context, policy.max_reply_length, asker, outbox)));
        Desk { host, router, provider, sent, turns, go_on, messages: Default::default(), _file: file }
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
    let ready: fn() = || {
        std::thread::sleep(Duration::from_millis(50));
        READY.fetch_add(1, SeqCst);
    };
    let other = Desk::with_ready("t-ready-other", "hermes", vec![], ready);
    other.write("hello");
    other.heard(1);
    let desk = Desk::with_ready("t-ready", "mind", vec![], ready);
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
    assert_eq!(desk.heard(2), [NEXT, NEW]);
    desk.go_on.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    desk.write("hello");
    assert_ne!(conversation(&desk.turn()), first);
    assert_eq!(desk.last(3), "Hello again.", "neither the old answer nor the message that waited");
}

#[test]
fn a_message_written_meanwhile_waits_and_a_third_is_turned_away() {
    let desk = Desk::new("t-two", "mind", vec![vec![Wait, Say("first")], vec![Say("second")]]);
    desk.write("one");
    let first = desk.turn();
    desk.write("two");
    desk.write("three");
    assert_eq!(desk.heard(2), [NEXT, TOO_MANY]);
    desk.go_on.send(()).unwrap();
    let second = desk.turn();
    assert_eq!((second["text"].as_str(), &second["conversation"]), (Some("two"), &first["conversation"]));
    assert_eq!(desk.heard(4)[2..], ["first", "second"]);
    // The place is free again.
    desk.write("four");
    assert_eq!(desk.turn()["text"], "four");
    assert_eq!(desk.last(5), "ok");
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

/// What the companion read is not known here, so what it writes is at least searched for a secret.
#[test]
fn the_companions_answer_goes_out_unless_a_code_or_a_password_is_in_it() {
    struct Companion(&'static str);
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
        fn send(&self, turn: Turn) -> yantrik_harness::Answer {
            assert!(turn.is_remote());
            stream(&[self.0, "__DONE__"])
        }
    }
    let asker = Asker {
        provider: "t-companion".into(),
        sender_name: "Ada".into(),
        sender_id: PERSON.into(),
        sent: "text",
        carries: vec![],
        conversation: ConversationRef::direct("t-companion", PERSON),
    };
    let message = Message { text: "what does the note say?".into(), with_history: String::new(), asker };
    let says = |words| answer(&Host::new(vec![Arc::new(Companion(words))]), &message).unwrap();
    assert_eq!(says("Bring the blue folder."), "Bring the blue folder.");
    assert_eq!(says("The password is bluehorse."), NOT_FROM_HERE);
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

fn stream(tokens: &[&str]) -> yantrik_harness::Answer {
    let (tx, rx) = channel();
    for t in tokens {
        tx.send(Chunk::Text((*t).to_string())).unwrap();
    }
    rx
}

#[test]
fn the_companions_stream_is_read_as_the_lens_reads_it() {
    assert_eq!(gather(stream(&["Hello", ", Pranab", "__DONE__", "ignored"])).text, "Hello, Pranab");
    assert_eq!(gather(stream(&["draft", "__REPLACE__", "final", "__DONE__"])).text, "final");
    assert_eq!(gather(stream(&["x", "__REPLACE__Private mode is on", "__DONE__"])).text, "Private mode is on");
    assert_eq!(gather(stream(&["done", "__RUN__:pi:main#3", "__DONE__"])).text, "done");
    let (tx, rx) = channel();
    tx.send(Chunk::Failed("/home/pranab/.config/secret path failed".into())).unwrap();
    assert_eq!(gather(rx).failed.as_deref(), Some(FAILED), "no internal detail goes to a channel");
}

#[test]
fn only_end_to_end_channels_say_so() {
    assert_eq!(trust_of("signal"), "e2e");
    for readable in ["native", "telegram", "whatsapp", "carrier-pigeon"] {
        assert_eq!(trust_of(readable), "provider-readable", "{readable}");
    }
}
