//! The bot behind Settings, "Phone": its key, the linking, and the poller, each changed at once and
//! with no restart (#2211).
//!
//! The key is kept in the credential vault, where the AI providers' keys are, and read from there
//! each time it is needed. It is in no log, in no file and in nothing `describe` says. The one who
//! presses is the person: `wire::phone` asks, and no action of the shell reaches this.
//!
//! A thread that checks a key or waits for a code belongs to one press ([`Door::turn`]): after the
//! next press it changes nothing any more.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use yantrik_chat::model::{ConversationKind, ConversationRef, InboundEvent, InboundMessage, OutboundMessage};
use yantrik_chat::provider::{ChatError, ChatProvider};
use yantrik_chat::providers::telegram::{looks_like_a_key, TelegramProvider};
use yantrik_companion::chat_bridge::ChatHandle;

use super::link::{self, Code, Heard, Link};
use super::lock::{self, WhileLocked};
use crate::provider_vault::{KeyVault, VaultError};

/// The channel's id, and where its key is in the vault.
pub const TELEGRAM: &str = "telegram";
const KEY_ID: &str = "phone:telegram";

const NO_KEY: &str = "That does not look like a bot's key. Copy the whole line @BotFather gave you.";
const UNKNOWN_KEY: &str = "Telegram does not know this key. Copy it again from @BotFather.";
const NO_ANSWER: &str = "Telegram did not answer. Check the connection and try again.";
const VAULT_SHUT: &str = "Unlock the credential vault, then try again.";
const VAULT_SILENT: &str = "The key could not be kept in the credential vault. Try again.";
const KEY_GONE: &str = "The key is no longer in the credential vault. Paste it again.";
const NOT_KEPT: &str = "This could not be saved, so the account was not linked. Try again.";
const NOT_KEPT_CHOICE: &str = "This could not be saved. Try again.";
const EXPIRED: &str = "The code was good for ten minutes. Get a new one.";
const BURNED: &str = "Five wrong codes were sent to the bot, so that code is no longer good. Get a new one.";
const LINKED: &str = "This Telegram account is linked. Ask me anything you would look up at your desk. Send /help to see what I can do from here.";

/// What the page shows.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Page {
    /// No bot: the field for its key.
    #[default]
    Empty,
    /// Telegram is asked about the key.
    Checking,
    /// The code to send to the bot.
    Code { bot: String, digits: String },
    /// The bot is known and nobody is linked.
    Ready { bot: String },
    Linked { bot: String, person: String, while_locked: WhileLocked },
}

/// Telegram, or a stand-in for it in the tests.
pub trait Bots: Send + Sync {
    fn name(&self, key: &str) -> Result<String, ChatError>;
    /// Hears every private chat, to find the one that sends the code.
    fn linking(&self, key: &str) -> Box<dyn ChatProvider>;
    /// Hears the linked chat and no other. `goes_on`: it was served before, and is told when it wrote meanwhile.
    fn serving(&self, key: &str, link: &Link, goes_on: bool) -> Box<dyn ChatProvider>;
}

struct Telegram;

impl Bots for Telegram {
    fn name(&self, key: &str) -> Result<String, ChatError> {
        TelegramProvider::for_linking(key.into()).bot_name()
    }
    fn linking(&self, key: &str) -> Box<dyn ChatProvider> {
        Box::new(TelegramProvider::for_linking(key.into()))
    }
    fn serving(&self, key: &str, link: &Link, goes_on: bool) -> Box<dyn ChatProvider> {
        let bot = TelegramProvider::new(key.into(), link.chat.clone());
        Box::new(if goes_on { bot.telling_what_was_missed() } else { bot })
    }
}

/// Starts the channels: for the config file's alone (`false`), or so that one can be added (`true`).
pub type StartChannels = Box<dyn Fn(bool) -> Option<ChatHandle> + Send + Sync>;
type Vault = Box<dyn Fn() -> Option<Arc<dyn KeyVault>> + Send + Sync>;

pub struct Door {
    bots: Box<dyn Bots>,
    vault: Vault,
    start: StartChannels,
    channels: Mutex<Option<ChatHandle>>,
    file: PathBuf,
    /// What the page shows, and a sentence about what just happened.
    shown: Mutex<(Page, String)>,
    /// Who is linked, as it is kept in `file`.
    linked: Mutex<Option<Link>>,
    /// Counts the presses: see the module's words.
    turn: AtomicU64,
    /// Held while a phone is linked or cut off, so that neither happens in the middle of the other.
    moving: Mutex<()>,
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

static DOOR: OnceLock<Arc<Door>> = OnceLock::new();

/// Start the channels of the config file, and keep how to add the phone's. Called once.
pub fn install(start: StartChannels) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let door = Door::new(Box::new(Telegram), Box::new(crate::provider_vault::current), start, home.join(".config/yantrik/phone.json"));
    let _ = DOOR.set(door);
}

pub fn door() -> Option<Arc<Door>> {
    DOOR.get().cloned()
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

fn who_of(link: &Link) -> super::chat::Who {
    (TELEGRAM.to_string(), link.chat.clone())
}

fn page_of(link: &Link) -> Page {
    Page::Linked { bot: link.bot.clone(), person: link.person.clone(), while_locked: link.while_locked }
}

/// What the page says of a key that did not do. Never Telegram's words, nor curl's.
fn no_to(why: &ChatError) -> &'static str {
    match why {
        ChatError::Auth(_) => UNKNOWN_KEY,
        _ => NO_ANSWER,
    }
}

impl Door {
    pub fn new(bots: Box<dyn Bots>, vault: Vault, start: StartChannels, file: PathBuf) -> Arc<Door> {
        let channels = Mutex::new(start(false));
        Arc::new(Door { bots, vault, start, channels, file, shown: Mutex::default(), linked: Mutex::default(), turn: AtomicU64::new(0), moving: Mutex::new(()), changed: OnceLock::new() })
    }

    pub fn shown(&self) -> (Page, String) {
        locked(&self.shown).clone()
    }

    /// Call `tell` whenever the page changes, from whatever thread changed it.
    pub fn on_change(&self, tell: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(tell));
    }

    fn show(&self, page: Page, note: &str) {
        *locked(&self.shown) = (page, note.to_string());
        if let Some(tell) = self.changed.get() {
            tell();
        }
    }

    fn press(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_current(&self, turn: u64) -> bool {
        self.turn.load(Ordering::SeqCst) == turn
    }

    /// After a start: the phone that was linked goes on. Waits for the vault if it is shut.
    pub fn resume(self: &Arc<Self>) {
        let turn = self.turn.load(Ordering::SeqCst);
        let Some(link) = link::read(&self.file) else { return };
        let mut key = self.key();
        // The vault answers through a worker that has much to do as the desktop starts.
        for _ in 0..5 {
            if key != Err(VaultError::Failed) {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
            key = self.key();
        }
        let _moving = locked(&self.moving);
        if !self.is_current(turn) {
            return;
        }
        let page = self.remember(&link);
        match key {
            Ok(Some(key)) => {
                self.serve(&key, &link, true);
                self.show(page, "");
            }
            Ok(None) => self.show(page, KEY_GONE),
            Err(VaultError::Locked) => {
                self.show(page, "Your Telegram account is answered once the credential vault is unlocked.");
                let door = self.clone();
                crate::provider_vault::after_open(move || {
                    // Off the thread that opened it, which may be the one that draws.
                    std::thread::spawn(move || {
                        if door.is_current(turn) {
                            door.resume();
                        }
                    });
                });
            }
            Err(VaultError::Failed) => self.show(page, "The credential vault did not answer, so your Telegram account is not answered. Restart the desktop."),
        }
    }

    /// The person gave the bot's key: ask Telegram about it, keep it, and show a code. A phone that was
    /// linked is not any more, from the moment the new key is known to be good.
    pub fn connect(self: &Arc<Self>, key: &str) {
        let turn = self.press();
        // What the page goes back to when the key is no good. The press ended a code that was shown.
        let before = match self.shown().0 {
            Page::Code { bot, .. } => Page::Ready { bot },
            Page::Checking => Page::Empty,
            page => page,
        };
        let key = key.trim();
        if !looks_like_a_key(key) {
            return self.show(before, NO_KEY);
        }
        self.show(Page::Checking, "");
        let answer = self.bots.name(key).and_then(|bot| Ok((bot, self.ears(key)?)));
        if !self.is_current(turn) {
            return;
        }
        let (bot, ears) = match answer {
            Ok(both) => both,
            Err(why) => return self.show(before, no_to(&why)),
        };
        // From here on no other press comes between: a key is not kept after an Unlink.
        let _moving = locked(&self.moving);
        if !self.is_current(turn) {
            return;
        }
        match (self.vault)().map_or(Err(VaultError::Failed), |vault| crate::provider_vault::keep(&*vault, KEY_ID, key)) {
            Ok(()) => {}
            Err(VaultError::Locked) => return self.show(before, VAULT_SHUT),
            Err(VaultError::Failed) => return self.show(before, VAULT_SILENT),
        }
        self.cut();
        self.show_a_code(turn, bot, ears);
    }

    /// Another code for the bot that is known.
    pub fn new_code(self: &Arc<Self>) {
        let turn = self.press();
        let (page, _) = self.shown();
        let Page::Ready { bot } = page.clone() else { return };
        let key = self.key();
        let ears = key.as_ref().ok().and_then(Option::as_ref).map(|key| self.ears(key));
        let _moving = locked(&self.moving);
        if !self.is_current(turn) {
            return;
        }
        match key {
            Ok(Some(_)) => match ears {
                Some(Ok(ears)) => self.show_a_code(turn, bot, ears),
                Some(Err(why)) => self.show(page, no_to(&why)),
                None => {}
            },
            Ok(None) => self.show(Page::Empty, KEY_GONE),
            Err(VaultError::Locked) => self.show(page, VAULT_SHUT),
            Err(VaultError::Failed) => self.show(page, VAULT_SILENT),
        }
    }

    /// What is written to the bot from now on. What came before is no try at a code: it is skipped here,
    /// before a code is shown.
    fn ears(&self, key: &str) -> Result<Box<dyn ChatProvider>, ChatError> {
        let mut ears = self.bots.linking(key);
        ears.connect()?;
        Ok(ears)
    }

    /// The person opens `app` to the linked account while the screen is locked, or shuts it. Only at the
    /// unlocked desktop.
    pub fn open_while_locked(&self, app: &str, on: bool) {
        let _moving = locked(&self.moving);
        if crate::picker::choose::locked() {
            return;
        }
        let Some(mut link) = locked(&self.linked).clone() else { return };
        let Some(choice) = link.while_locked.with(app, on) else { return };
        link.while_locked = choice;
        let kept = link::keep(&self.file, Some(&link));
        // What is shut is shut at once, kept or not.
        if kept.is_ok() || !on {
            self.remember(&link);
        }
        let Some(link) = locked(&self.linked).clone() else { return };
        self.show(page_of(&link), if kept.is_ok() { "" } else { NOT_KEPT_CHOICE });
    }

    /// `link` is the one that holds, and what it opens under the lock with it.
    fn remember(&self, link: &Link) -> Page {
        lock::set(&who_of(link), link.while_locked);
        *locked(&self.linked) = Some(link.clone());
        page_of(link)
    }

    /// Nobody is linked from now on, and the key is forgotten. Also what ends a code that is shown.
    pub fn unlink(&self) {
        let _moving = locked(&self.moving);
        self.press();
        let was_linked = matches!(self.shown().0, Page::Linked { .. });
        self.cut();
        self.show(Page::Empty, if was_linked { "Your Telegram account is no longer linked." } else { "" });
        let forget = |vault: Option<Arc<dyn KeyVault>>| vault.map_or(Ok(()), |vault| vault.remove(KEY_ID));
        if forget((self.vault)()) == Err(VaultError::Locked) {
            crate::provider_vault::after_open(|| {
                std::thread::spawn(|| {
                    // Not one that was given since.
                    if door().is_none_or(|d| d.shown().0 == Page::Empty) {
                        let _ = crate::provider_vault::current().map(|vault| vault.remove(KEY_ID));
                    }
                });
            });
        }
    }

    /// The linked phone is heard and answered no more.
    fn cut(&self) {
        if let Some(channels) = locked(&self.channels).as_mut() {
            channels.end(TELEGRAM);
        }
        crate::channels::forget(TELEGRAM);
        if let Some(link) = locked(&self.linked).take() {
            lock::forget(&who_of(&link));
        }
        if let Err(why) = link::keep(&self.file, None) {
            tracing::error!(kind = yantrik_ipc_transport::service_kind(&why), "the record of the linked phone could not be removed");
        }
    }

    fn key(&self) -> Result<Option<String>, VaultError> {
        (self.vault)().ok_or(VaultError::Failed)?.value(KEY_ID)
    }

    fn serve(&self, key: &str, link: &Link, goes_on: bool) {
        let mut channels = locked(&self.channels);
        if channels.is_none() {
            *channels = (self.start)(true);
        }
        match channels.as_mut() {
            Some(channels) => channels.serve(self.bots.serving(key, link, goes_on), &link.chat),
            None => tracing::error!("the channels could not be started, so the phone is not answered"),
        }
    }

    fn show_a_code(self: &Arc<Self>, turn: u64, bot: String, ears: Box<dyn ChatProvider>) {
        let Some(code) = Code::fresh(Instant::now()) else {
            return self.show(Page::Ready { bot }, "No code could be made. Try again.");
        };
        self.show(Page::Code { bot: bot.clone(), digits: code.digits.clone() }, "");
        let door = self.clone();
        let waits = std::thread::Builder::new().name("phone-link".into()).spawn(move || door.wait_for(turn, code, ears, bot));
        if waits.is_err() {
            tracing::error!("no thread to wait for the phone's code");
        }
    }

    /// Hear the bot's private chats until one sends the code, the code ends, or something else is pressed.
    fn wait_for(self: Arc<Self>, turn: u64, mut code: Code, mut ears: Box<dyn ChatProvider>, bot: String) {
        while self.is_current(turn) {
            if code.burned() || code.expired(Instant::now()) {
                return self.show(Page::Ready { bot }, if code.burned() { BURNED } else { EXPIRED });
            }
            let Ok(heard) = ears.poll() else {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            };
            if !self.is_current(turn) {
                return;
            }
            for event in heard {
                let InboundEvent::Message(message) = event else { continue };
                if message.conversation.kind != ConversationKind::Direct || message.sender.is_bot {
                    continue;
                }
                if code.hear(message.content.text().unwrap_or_default(), Instant::now()) == Heard::Right {
                    return self.link(turn, bot, &message);
                }
            }
        }
    }

    fn link(&self, turn: u64, bot: String, message: &InboundMessage) {
        let key = self.key();
        let _moving = locked(&self.moving);
        if !self.is_current(turn) {
            return;
        }
        let Ok(Some(key)) = key else { return self.show(Page::Ready { bot }, VAULT_SHUT) };
        // The first name alone: it is what the page says.
        let person = message.sender.display_name.split_whitespace().next().unwrap_or("yours").chars().filter(|c| !c.is_control()).take(40).collect();
        let link = Link { bot, chat: message.sender.id.clone(), person, while_locked: WhileLocked::default() };
        if let Err(why) = link::keep(&self.file, Some(&link)) {
            tracing::error!(kind = yantrik_ipc_transport::service_kind(&why), "the linked phone could not be kept");
            return self.show(Page::Ready { bot: link.bot }, NOT_KEPT);
        }
        let page = self.remember(&link);
        self.serve(&key, &link, false);
        tracing::info!("a Telegram account was linked");
        if let Some(sender) = self.bots.serving(&key, &link, false).outbound() {
            let _ = sender.send(&ConversationRef::direct(TELEGRAM, &link.chat), &OutboundMessage::text(LINKED));
        }
        self.show(page, "");
    }
}

#[cfg(test)]
#[path = "door_tests.rs"]
mod tests;
