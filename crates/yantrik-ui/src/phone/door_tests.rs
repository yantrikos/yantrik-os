//! Linking a phone against a stand-in for Telegram and the real router and manager.
use std::collections::{HashMap, VecDeque};

use super::*;
use yantrik_chat::model::*;
use yantrik_chat::provider::{Outbound, ProviderCapabilities};

const KEY: &str = "111:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr";
const OTHER_KEY: &str = "222:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr";

/// What Telegram holds for each key: what was written to the bot, until somebody asks for what came after it.
#[derive(Default)]
struct Cloud {
    waiting: Mutex<HashMap<String, VecDeque<InboundEvent>>>,
    sent: Mutex<Vec<String>>,
    down: std::sync::atomic::AtomicBool,
}

#[derive(Clone)]
struct Fake(Arc<Cloud>);

struct Bot {
    cloud: Arc<Cloud>,
    key: String,
    /// The linked chat, or every one.
    only: Option<String>,
    after: i64,
}

impl Bots for Fake {
    fn name(&self, key: &str) -> Result<String, ChatError> {
        match key {
            _ if self.0.down.load(Ordering::SeqCst) => Err(ChatError::Network("down".into())),
            KEY => Ok("first_bot".into()),
            OTHER_KEY => Ok("second_bot".into()),
            _ => Err(ChatError::Auth("Unauthorized".into())),
        }
    }
    fn linking(&self, key: &str, after: i64) -> Box<dyn ChatProvider> {
        Box::new(Bot { cloud: self.0.clone(), key: key.into(), only: None, after })
    }
    fn serving(&self, key: &str, link: &Link) -> Box<dyn ChatProvider> {
        Box::new(Bot { cloud: self.0.clone(), key: key.into(), only: Some(link.chat.clone()), after: link.after })
    }
}

impl Outbound for Fake {
    fn send(&self, to: &ConversationRef, message: &OutboundMessage) -> Result<SendReceipt, ChatError> {
        if let OutboundContent::Text(text) = &message.content {
            self.0.sent.lock().unwrap().push(format!("{}: {text}", to.id));
        }
        Ok(SendReceipt { message: MessageRef { provider: TELEGRAM.into(), id: "1".into() }, timestamp_ms: 0 })
    }
}

impl ChatProvider for Bot {
    fn id(&self) -> &'static str {
        TELEGRAM
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::minimal()
    }
    fn outbound(&self) -> Option<Arc<dyn Outbound>> {
        Some(Arc::new(Fake(self.cloud.clone())))
    }
    fn connect(&mut self) -> Result<(), ChatError> {
        Ok(())
    }
    fn disconnect(&mut self) -> Result<(), ChatError> {
        Ok(())
    }
    fn health(&self) -> ProviderHealth {
        ProviderHealth::Connected
    }
    fn poll(&mut self) -> Result<Vec<InboundEvent>, ChatError> {
        std::thread::sleep(Duration::from_millis(5));
        let number = |e: &InboundEvent| match e {
            InboundEvent::Message(m) => m.event_id.parse::<i64>().unwrap(),
            other => panic!("{other:?}"),
        };
        let mut waiting = self.cloud.waiting.lock().unwrap();
        let held = waiting.entry(self.key.clone()).or_default();
        held.retain(|e| number(e) > self.after);
        let all: Vec<InboundEvent> = held.iter().cloned().collect();
        self.after = all.last().map_or(self.after, number);
        Ok(all.into_iter().filter(|e| matches!((e, &self.only), (_, None)) || matches!(e, InboundEvent::Message(m) if Some(&m.sender.id) == self.only.as_ref())).collect())
    }
    fn send(&mut self, _: &ConversationRef, _: &OutboundMessage) -> Result<SendReceipt, ChatError> {
        Err(ChatError::Unsupported)
    }
}

/// A vault in memory, which can be shut.
#[derive(Default)]
struct Safe {
    held: Mutex<HashMap<String, String>>,
    shut: std::sync::atomic::AtomicBool,
}

impl Safe {
    fn open(&self) -> Result<MutexGuard<'_, HashMap<String, String>>, VaultError> {
        if self.shut.load(Ordering::SeqCst) { Err(VaultError::Locked) } else { Ok(self.held.lock().unwrap()) }
    }
}

impl KeyVault for Safe {
    fn store(&self, id: &str, value: &str) -> Result<(), VaultError> {
        self.open()?.insert(id.into(), value.into());
        Ok(())
    }
    fn value(&self, id: &str) -> Result<Option<String>, VaultError> {
        Ok(self.open()?.get(id).cloned())
    }
    fn remove(&self, id: &str) -> Result<(), VaultError> {
        self.open()?.remove(id);
        Ok(())
    }
}

struct Rig {
    dir: Arc<tempfile::TempDir>,
    cloud: Arc<Cloud>,
    safe: Arc<Safe>,
    door: Arc<Door>,
    /// Who was answered, and what they wrote.
    asked: Arc<Mutex<Vec<String>>>,
    messages: AtomicU64,
}

impl Rig {
    fn new() -> Rig {
        let rig = Rig::again(Arc::new(tempfile::tempdir().unwrap()), Arc::default(), Arc::default());
        rig.messages.store(1, Ordering::SeqCst);
        rig
    }

    /// The desktop starts beside what an earlier one kept.
    fn again(dir: Arc<tempfile::TempDir>, cloud: Arc<Cloud>, safe: Arc<Safe>) -> Rig {
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut config = yantrik_companion::config::CompanionConfig::default();
        config.yantrikdb.db_path = dir.path().join("mind.db").to_string_lossy().into_owned();
        let heard = asked.clone();
        let start = move |to_add_one| {
            let heard = heard.clone();
            yantrik_companion::chat_bridge::start_chat(
                &config,
                to_add_one,
                Box::new(move |text, _, _, asker, _| {
                    heard.lock().unwrap().push(format!("{}: {text}", asker.sender_id));
                    None
                }),
                Box::new(|_, _, _, _| {}),
                Box::new(|| false),
            )
        };
        let vault = safe.clone();
        let door = Door::new(
            Box::new(Fake(cloud.clone())),
            Box::new(move || Some(vault.clone() as Arc<dyn KeyVault>)),
            Box::new(start),
            dir.path().join("phone.json"),
        );
        Rig { dir, cloud, safe, door, asked, messages: AtomicU64::new(100) }
    }

    fn write(&self, key: &str, from: &str, text: &str) {
        let n = self.messages.fetch_add(1, Ordering::SeqCst).to_string();
        let message = InboundMessage {
            event_id: format!("{}{n}", std::process::id()),
            conversation: ConversationRef::direct(TELEGRAM, from),
            message: MessageRef { provider: TELEGRAM.into(), id: n },
            sender: ActorRef { id: from.into(), display_name: if from == "42" { "Ada Lovelace" } else { "Somebody" }.into(), is_bot: false },
            timestamp_ms: 0,
            content: MessageContent::Text { text: text.into() },
            reply_to: None,
            mentions_ai: false,
            raw: None,
        };
        self.cloud.waiting.lock().unwrap().entry(key.into()).or_default().push_back(InboundEvent::Message(message));
    }

    fn page(&self) -> Page {
        self.door.shown().0
    }

    fn until(&self, what: &str, is: impl Fn(&Page) -> bool) -> Page {
        let until = Instant::now() + Duration::from_secs(15);
        while !is(&self.page()) {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.page()
    }

    fn code(&self) -> String {
        match self.page() {
            Page::Code { digits, .. } => digits,
            _ => panic!("no code is shown: {}", self.door.shown().1),
        }
    }

    fn link(&self, key: &str) {
        self.door.connect(key);
        self.write(key, "42", &self.code());
        self.until("the phone is linked", |p| matches!(p, Page::Linked { .. }));
    }

    fn asked(&self, n: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(15);
        while self.asked.lock().unwrap().len() < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.asked.lock().unwrap().clone()
    }

    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn wrong(code: &str, n: u32) -> String {
    format!("{:06}", (code.parse::<u32>().unwrap() + n) % 1_000_000)
}

#[test]
fn a_key_that_is_none_or_unknown_changes_nothing() {
    let rig = Rig::new();
    for (key, said) in [("", NO_KEY), ("my key", NO_KEY), ("333:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr", UNKNOWN_KEY)] {
        rig.door.connect(key);
        assert!(rig.door.shown() == (Page::Empty, said.to_string()), "{key}: {}", rig.door.shown().1);
    }
    rig.cloud.down.store(true, Ordering::SeqCst);
    rig.door.connect(KEY);
    assert_eq!(rig.door.shown().1, NO_ANSWER);
    assert!(rig.safe.held.lock().unwrap().is_empty());
}

#[test]
fn the_first_private_chat_that_sends_the_code_is_linked_and_is_the_only_one_heard() {
    let rig = Rig::new();
    rig.door.connect(&format!("  {KEY}\n"));
    let code = rig.code();
    rig.write(KEY, "99", "/start");
    rig.write(KEY, "99", &wrong(&code, 1));
    rig.write(KEY, "42", &code);
    rig.write(KEY, "99", &code);
    let page = rig.until("linked", |p| matches!(p, Page::Linked { .. }));
    assert!(page == Page::Linked { bot: "first_bot".into(), person: "Ada".into() });
    rig.write(KEY, "99", "what is on today?");
    rig.write(KEY, "42", "what is on today?");
    assert_eq!(rig.asked(1), ["42: what is on today?"], "and the code itself is no question");
    rig.settle();
    assert_eq!(rig.asked(1).len(), 1);
    assert_eq!(*rig.cloud.sent.lock().unwrap(), [format!("42: {LINKED}")], "a stranger hears nothing");
    let kept = std::fs::read_to_string(rig.dir.path().join("phone.json")).unwrap();
    assert!(!kept.contains(KEY) && !kept.contains("AAbb"), "the key is in the vault alone");
    assert_eq!(rig.safe.held.lock().unwrap()[KEY_ID], KEY);
}

#[test]
fn five_wrong_codes_burn_it_and_the_right_one_links_nobody_after() {
    let rig = Rig::new();
    rig.door.connect(KEY);
    let code = rig.code();
    for n in 1..=5 {
        rig.write(KEY, if n % 2 == 0 { "99" } else { "42" }, &wrong(&code, n));
    }
    rig.write(KEY, "42", &code);
    rig.until("burned", |p| matches!(p, Page::Ready { .. }));
    assert_eq!(rig.door.shown().1, BURNED);
    rig.write(KEY, "42", &code);
    rig.settle();
    assert!(matches!(rig.page(), Page::Ready { .. }) && rig.asked(0).is_empty());
    // Telegram still holds the five, and they are no tries at the next one.
    rig.door.new_code();
    rig.write(KEY, "42", &rig.code());
    rig.until("the new code is good", |p| matches!(p, Page::Linked { .. }));
}

#[test]
fn unlinking_ends_it_at_once_and_forgets_the_key() {
    let rig = Rig::new();
    rig.link(KEY);
    rig.door.unlink();
    assert!(rig.page() == Page::Empty);
    rig.write(KEY, "42", "are you there?");
    rig.settle();
    assert!(rig.asked(0).is_empty());
    assert!(rig.safe.held.lock().unwrap().is_empty() && !rig.dir.path().join("phone.json").exists());
    // A code that is shown ends with it too.
    rig.door.connect(KEY);
    let code = rig.code();
    rig.door.unlink();
    rig.write(KEY, "42", &code);
    rig.settle();
    assert!(rig.page() == Page::Empty);
}

#[test]
fn another_key_stops_the_old_bot_and_its_phone_has_to_be_linked_again() {
    let rig = Rig::new();
    rig.link(KEY);
    rig.write(KEY, "42", "one");
    assert_eq!(rig.asked(1), ["42: one"]);
    // One that is no good changes nothing: the phone goes on.
    rig.door.connect("333:AAbbCCddEEffGGhhIIjjKKllMMnnOOppQQr");
    assert!(matches!(rig.page(), Page::Linked { .. }));
    rig.write(KEY, "42", "two");
    assert_eq!(rig.asked(2)[1], "42: two");
    rig.door.connect(OTHER_KEY);
    rig.write(KEY, "42", "three, to the old bot");
    rig.write(OTHER_KEY, "42", "four, before the code");
    rig.settle();
    assert_eq!(rig.asked(2).len(), 2, "neither is a question");
    rig.write(OTHER_KEY, "42", &rig.code());
    rig.until("linked again", |p| *p == Page::Linked { bot: "second_bot".into(), person: "Ada".into() });
    rig.write(OTHER_KEY, "42", "five");
    assert_eq!(rig.asked(3)[2], "42: five");
}

#[test]
fn a_linked_phone_is_served_again_after_a_restart_and_waits_for_a_shut_vault() {
    let rig = Rig::new();
    rig.link(KEY);
    drop(rig.door.channels.lock().unwrap().take());
    let again = Rig::again(rig.dir.clone(), rig.cloud.clone(), rig.safe.clone());
    assert!(again.page() == Page::Empty, "until it looked");
    again.door.resume();
    assert!(again.page() == Page::Linked { bot: "first_bot".into(), person: "Ada".into() });

    let _turn = crate::provider_vault::deferred_queue_turn();
    rig.safe.shut.store(true, Ordering::SeqCst);
    let shut = Rig::again(rig.dir.clone(), Arc::default(), rig.safe.clone());
    shut.door.resume();
    assert!(matches!(shut.page(), Page::Linked { .. }) && shut.door.shown().1.contains("unlocked"));
    shut.write(KEY, "42", "hello");
    shut.settle();
    assert!(shut.asked(0).is_empty());
    rig.safe.shut.store(false, Ordering::SeqCst);
    crate::provider_vault::opened();
    assert_eq!(shut.asked(1), ["42: hello"]);
}

#[test]
fn a_shut_vault_links_nothing() {
    let rig = Rig::new();
    rig.safe.shut.store(true, Ordering::SeqCst);
    rig.door.connect(KEY);
    assert!(rig.door.shown() == (Page::Empty, VAULT_SHUT.to_string()));
}
