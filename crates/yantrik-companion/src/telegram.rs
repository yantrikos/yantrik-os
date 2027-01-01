//! A message to the Telegram chat that the config file names. What the person writes from there is
//! read by `yantrik-chat` and answered by the desktop (`channels`), never here.

use yantrik_chat::model::{ConversationRef, OutboundMessage};
use yantrik_chat::provider::ChatProvider;
use yantrik_chat::providers::telegram::TelegramProvider;

use crate::config::TelegramConfig;

/// Send `text` to the configured chat. The bot's key is on no command line and in no error.
pub fn send_message(config: &TelegramConfig, text: &str) -> Result<(), String> {
    let token = config.bot_token.as_deref().ok_or("No bot_token configured")?;
    let chat = config.chat_id.as_deref().ok_or("No chat_id configured")?;
    let mut bot = TelegramProvider::new(token.to_string(), chat.to_string());
    bot.send(&ConversationRef::direct("telegram", chat), &OutboundMessage::text(text)).map(|_| ()).map_err(|e| e.to_string())
}
