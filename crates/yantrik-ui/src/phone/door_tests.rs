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
    /// What came up to this message is not given; `None` until it begins.
    after: Option<i64>,
    /// Who wrote before it began, to be said once.
    missed: Option<String>,
}

fn message(id: i64, from: &str, content: MessageContent) -> InboundMessage {
    InboundMessage {
        event_id: id.to_string(),
        conversation: ConversationRef::direct(TELEGRAM, from),
        message: MessageRef { provider: TELEGRAM.into(), id: id.to_string() },
        sender: ActorRef { id: from.into(), display_name: if from == "42" { "Ada Lovelace" } else { "Somebody" }.into(), is_bot: false },
        timestamp_ms: 0,
        content,
        reply_to: None,
        mentions_ai: false,
        raw: None,
    }
}

fn number(event: &InboundEvent) -> i64 {
    match event {
        InboundEvent::Message(m) => m.event_id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

impl Cloud {
    fn last(&self, key: &str) -> i64 {
        self.waiting.lock().unwrap().get(key).and_then(|held| held.back()).map_or(0, number)
    }
}

impl Bots for Fake {
    fn name(&self, key: &str) -> Result<String, ChatError> {
        match key {
            _ if self.0.down.load(Ordering::SeqCst) => Err(ChatError::Network(format!("curl: no way to https://api.telegram.org/bot{key}/getMe"))),
            KEY => Ok("first_bot".into()),
            OTHER_KEY => Ok("second_bot".into()),
            _ => Err(ChatError::Auth(format!("Unauthorized: {key}"))),
        }
    }
    fn linking(&self, key: &str) -> Box<dyn ChatProvider> {
        Box::new(Bot { cloud: self.0.clone(), key: key.into(), only: None, after: None, missed: None })
    }
    fn serving(&self, key: &str, link: &Link, goes_on: bool) -> Box<dyn ChatProvider> {
        let wrote = self.0.waiting.lock().unwrap().get(key).is_some_and(|held| held.iter().any(|e| matches!(e, InboundEvent::Message(m) if m.sender.id == link.chat)));
        Box::new(Bot { cloud: self.0.clone(), key: key.into(), only: Some(link.chat.clone()), after: Some(self.0.last(key)), missed: (goes_on && wrote).then(|| link.chat.clone()) })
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
        self.after.get_or_insert(self.cloud.last(&self.key));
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
        if let Some(who) = self.missed.take() {
            return Ok(vec![InboundEvent::Message(message(self.after.unwrap(), &who, MessageContent::Missed))]);
        }
        let after = self.after.expect("it began");
        let mut waiting = self.cloud.waiting.lock().unwrap();
        let held = waiting.entry(self.key.clone()).or_default();
        held.retain(|e| number(e) > after);
        let all: Vec<InboundEvent> = held.iter().cloned().collect();
        self.after = Some(all.last().map_or(after, number));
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
                    heard.lock().unwrap().push(format!("{}: {}", asker.sender_id, if asker.sent == "text" { text } else { asker.sent }));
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
        let n = self.messages.fetch_add(1, Ordering::SeqCst);
        let message = message(format!("{}{n}", std::process::id()).parse().unwrap(), from, MessageContent::Text { text: text.into() });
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
        self.link_as(key, "42");
    }

    fn link_as(&self, key: &str, who: &str) {
        self.door.connect(key);
        self.write(key, who, &self.code());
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
    assert!(page == Page::Linked { bot: "first_bot".into(), person: "Ada".into(), while_locked: WhileLocked::default() });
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
    // Written before there was a code: no tries at it.
    for n in 0..9 {
        rig.write(KEY, "99", &format!("{n:06}"));
    }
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
    rig.until("linked again", |p| matches!(p, Page::Linked { bot, .. } if bot == "second_bot"));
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
    assert!(matches!(again.page(), Page::Linked { person, .. } if person == "Ada"));

    let _turn = crate::provider_vault::deferred_queue_turn();
    rig.safe.shut.store(true, Ordering::SeqCst);
    let shut = Rig::again(rig.dir.clone(), Arc::default(), rig.safe.clone());
    shut.door.resume();
    assert!(matches!(shut.page(), Page::Linked { .. }) && shut.door.shown().1.contains("unlocked"));
    shut.write(KEY, "42", "while nobody listened");
    shut.settle();
    assert!(shut.asked(0).is_empty());
    rig.safe.shut.store(false, Ordering::SeqCst);
    crate::provider_vault::opened();
    shut.until("it is served", |_| shut.door.shown().1.is_empty());
    shut.write(KEY, "42", "hello");
    assert_eq!(shut.asked(2), ["42: missed", "42: hello"], "and not what was written before this poller began");
}

#[test]
fn a_shut_vault_links_nothing() {
    let rig = Rig::new();
    rig.safe.shut.store(true, Ordering::SeqCst);
    rig.door.connect(KEY);
    assert!(rig.door.shown() == (Page::Empty, VAULT_SHUT.to_string()));
}

#[test]
fn what_is_open_while_locked_is_off_at_first_kept_with_the_link_and_ends_with_it() {
    let rig = Rig::new();
    let who = (TELEGRAM.to_string(), "77".to_string());
    let chosen = |rig: &Rig| match rig.page() {
        Page::Linked { while_locked, .. } => while_locked,
        _ => panic!("nobody is linked"),
    };
    rig.door.open_while_locked("calendar", true);
    assert!(rig.page() == Page::Empty, "with nobody linked there is nothing to open");
    rig.link_as(KEY, "77");
    assert!(chosen(&rig) == WhileLocked::default() && lock::open_apps(&who, true).is_empty());
    rig.door.open_while_locked("calendar", true);
    rig.door.open_while_locked("email", true);
    assert!(chosen(&rig) == WhileLocked { calendar: true, ..Default::default() });
    assert_eq!(lock::open_apps(&who, true), ["calendar"]);
    // The next start of the desktop.
    drop(rig.door.channels.lock().unwrap().take());
    let again = Rig::again(rig.dir.clone(), rig.cloud.clone(), rig.safe.clone());
    again.door.resume();
    assert!(chosen(&again).calendar);
    // One that cannot be kept is not opened; one that is shut is shut all the same.
    std::fs::remove_file(rig.dir.path().join("phone.json")).unwrap();
    std::fs::create_dir(rig.dir.path().join("phone.json")).unwrap();
    again.door.open_while_locked("notes", true);
    assert!(!chosen(&again).notes && again.door.shown().1 == NOT_KEPT_CHOICE);
    again.door.open_while_locked("calendar", false);
    assert!(!chosen(&again).calendar && lock::open_apps(&who, true).is_empty());
    std::fs::remove_dir(rig.dir.path().join("phone.json")).unwrap();
    again.door.open_while_locked("weather", true);
    again.door.unlink();
    assert!(lock::open_apps(&who, true).is_empty());
    again.link_as(KEY, "77");
    assert!(chosen(&again) == WhileLocked::default(), "off again for the next link");
    again.door.unlink();
}

/// The key goes in by the field and is in the vault after it, and nowhere a mind, a log or a person beside the screen could find it. What
/// curl is given is looked at in `yantrik-chat` (tests/telegram_key.rs).
#[test]
fn the_key_is_in_nothing_that_is_shown_kept_or_logged() {
    use slint::ComponentHandle;
    let secret = KEY.split(':').nth(1).unwrap();
    let (shown, logged) = yantrik_log_catch::logged(|| {
        let rig = Rig::new();
        let mut shown = Vec::new();
        let mut look = |rig: &Rig| shown.push(rig.door.shown().1);
        // Telegram cannot be reached, and says no: the fakes put the key into their words.
        rig.cloud.down.store(true, Ordering::SeqCst);
        rig.door.connect(KEY);
        look(&rig);
        rig.cloud.down.store(false, Ordering::SeqCst);
        let unknown = format!("333:{secret}");
        rig.door.connect(&unknown);
        look(&rig);
        rig.link(KEY);
        look(&rig);
        // Everything that is kept beside the vault.
        for file in std::fs::read_dir(rig.dir.path()).unwrap().flatten() {
            shown.push(String::from_utf8_lossy(&std::fs::read(file.path()).unwrap()).into_owned());
        }
        shown
    });
    assert_eq!(shown[..2], [NO_ANSWER.to_string(), UNKNOWN_KEY.to_string()], "sentences of ours");
    assert!(!logged.is_empty(), "the lines are caught");
    for what in shown.iter().chain(&logged) {
        assert!(!what.contains(secret), "{what}");
    }
    // `describe` of Settings, with the key typed in the field. The shell's other words are read from the same properties, and no file of its
    // surface names this one (`wire::phone`'s test).
    let described = std::thread::Builder::new().stack_size(24 * 1024 * 1024).spawn(|| {
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        let ui = crate::App::new().unwrap();
        ui.global::<crate::PhoneState>().set_key(KEY.into());
        ui.set_settings_category(9);
        crate::control_settings::section(&ui, 7).to_string()
    });
    let described = described.unwrap().join().unwrap();
    assert!(described.contains("\"category\":9") && !described.contains(secret), "{described}");
}

struct Headless;
impl slint::platform::Platform for Headless {
    fn create_window_adapter(&self) -> Result<std::rc::Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}
