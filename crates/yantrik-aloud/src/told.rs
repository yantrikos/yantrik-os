//! The chats that were told, once, that they are private (`PRIVATE_CHAT`): once per chat, however the person goes back and forth.

/// The most chats kept: past it the oldest is forgotten (and may be told once more).
const MOST: usize = 256;

#[derive(Debug, Default)]
pub struct Told(Vec<String>);

impl Told {
    pub const fn new() -> Told {
        Told(Vec::new())
    }

    pub fn has(&self, chat: &str) -> bool {
        self.0.iter().any(|c| c == chat)
    }

    pub fn add(&mut self, chat: &str) {
        if !self.has(chat) {
            if self.0.len() >= MOST {
                self.0.remove(0);
            }
            self.0.push(chat.to_string());
        }
    }
}
