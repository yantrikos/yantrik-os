//! Telegram provider — bidirectional via Bot API long-polling.
//!
//! Uses `curl` for HTTP (same pattern as existing telegram.rs in companion).
//! Implements: poll (long-poll), send (text, voice), typing, reactions, media download.

use crate::model::*;
use crate::provider::*;

/// Where the Bot API answers.
const API: &str = "https://api.telegram.org";

/// What is asked for: new messages. Not edits, which start nothing.
const WANTED: [&str; 1] = ["message"];

/// Whose messages are read at all. Everybody else's are dropped before anything looks at them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Listen {
    /// The one chat the bot is for.
    Only(String),
    /// Any private chat, while a phone is being linked: what it sent is compared with the code.
    Private,
}

impl Listen {
    fn takes(&self, chat_id: &str, chat: &serde_json::Value) -> bool {
        match self {
            Listen::Only(id) => id == chat_id,
            Listen::Private => chat["type"].as_str() == Some("private"),
        }
    }
}

/// Whether `token` has the shape of a bot's key, so that nothing else ever becomes part of an address.
pub fn looks_like_a_key(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, secret)| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
            && (30..=64).contains(&secret.len())
            && secret.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Telegram Bot API provider.
pub struct TelegramProvider {
    api: String,
    bot_token: String,
    listen: Listen,
    last_update_id: i64,
    /// What was written before this poller began is skipped, once.
    began: bool,
    /// Say once that somebody wrote before it began ([`TelegramProvider::telling_what_was_missed`]).
    tells_missed: bool,
    missed: Option<InboundMessage>,
    health: ProviderHealth,
    /// Long-poll timeout in seconds.
    poll_timeout: u64,
}

impl TelegramProvider {
    pub fn new(bot_token: String, chat_id: String) -> Self {
        Self::listening(bot_token, Listen::Only(chat_id), 30)
    }

    /// The bot while a phone is being linked: every private chat is heard, and each question to
    /// Telegram is short, so that a link that is given up ends soon.
    pub fn for_linking(bot_token: String) -> Self {
        Self::listening(bot_token, Listen::Private, 5)
    }

    fn listening(bot_token: String, listen: Listen, poll_timeout: u64) -> Self {
        Self { api: API.into(), bot_token, listen, last_update_id: 0, began: false, tells_missed: false, missed: None, health: ProviderHealth::Disconnected, poll_timeout }
    }

    /// Ask another server than Telegram's: a stand-in on this machine, for tests.
    pub fn at(mut self, api: &str) -> Self {
        self.api = api.trim_end_matches('/').into();
        self
    }

    /// For a poller that goes on after a pause: one [`MessageContent::Missed`] when the chat it is for wrote
    /// meanwhile, and nothing when only others did.
    pub fn telling_what_was_missed(mut self) -> Self {
        self.tells_missed = true;
        self
    }

    /// The updates from `offset` on, without waiting for any.
    fn waiting(&self, offset: i64) -> Result<Vec<serde_json::Value>, ChatError> {
        let mut answer = self.api_call("getUpdates", &serde_json::json!({ "offset": offset, "timeout": 0, "allowed_updates": WANTED }))?;
        Ok(match answer["result"].take() {
            serde_json::Value::Array(updates) => updates,
            _ => Vec::new(),
        })
    }

    /// Whether the chat it is for is among those who wrote before it began. Telegram gives a hundred at a
    /// time; past some pages of others nothing is said.
    fn look_for_missed(&mut self) -> Result<(), ChatError> {
        let mut offset = 0;
        for _ in 0..20 {
            let page = self.waiting(offset)?;
            let Some(last) = page.last().and_then(|u| u["update_id"].as_i64()) else { break };
            let theirs = page.iter().filter_map(|u| match parse_telegram_message(&u["message"], &self.listen, u["update_id"].as_i64()?)? {
                InboundEvent::Message(message) => Some(message),
                _ => None,
            });
            if let Some(message) = theirs.last() {
                self.missed = Some(InboundMessage { content: MessageContent::Missed, reply_to: None, raw: None, ..message });
            }
            offset = last + 1;
        }
        Ok(())
    }

    /// The bot's own name on Telegram (`getMe`), which also says whether the key is good.
    pub fn bot_name(&self) -> Result<String, ChatError> {
        let me = self.api_call("getMe", &serde_json::json!({}))?;
        me["result"]["username"].as_str().map(str::to_string).ok_or_else(|| ChatError::Provider("no name in the answer".into()))
    }

    /// The one chat this bot is for; while linking there is none.
    fn chat_id(&self) -> &str {
        match &self.listen {
            Listen::Only(id) => id,
            Listen::Private => "",
        }
    }

    /// Run `curl` with `args`, and with `config` on its stdin: the address holds the bot's key, and a
    /// command line can be read by every account on the machine (security review, 29 Sep 2026).
    fn curl(&self, args: &[&str], config: &str) -> Result<Vec<u8>, ChatError> {
        use std::io::Write;
        let failed = |e: std::io::Error| ChatError::Network(format!("curl did not run: {:?}", e.kind()));
        let mut child = std::process::Command::new("curl")
            .args(["-s", "--connect-timeout", "5"])
            .args(args)
            .args(["-K", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(failed)?;
        let mut stdin = child.stdin.take().ok_or_else(|| ChatError::Network("curl has no stdin".into()))?;
        stdin.write_all(config.as_bytes()).map_err(failed)?;
        drop(stdin);
        Ok(child.wait_with_output().map_err(failed)?.stdout)
    }

    fn address(&self, path: &str) -> String {
        format!("url = \"{}\"\n", curl_quote(&format!("{}/{path}", self.api)))
    }

    fn method(&self, method: &str) -> String {
        self.address(&format!("bot{}/{method}", self.bot_token))
    }

    /// Send a file as a form, and the message it became.
    fn send_form(&self, method: &str, fields: &[String]) -> Result<SendReceipt, ChatError> {
        let mut args = vec!["--max-time", "30"];
        for field in fields {
            args.extend(["-F", field.as_str()]);
        }
        Ok(receipt_of(&answer_of(&self.curl(&args, &self.method(method))?)?))
    }

    /// Execute a Telegram Bot API method via curl.
    fn api_call(&self, method: &str, body: &serde_json::Value) -> Result<serde_json::Value, ChatError> {
        let config = format!("{}data = \"{}\"\n", self.method(method), curl_quote(&body.to_string()));
        let max_time = if method == "getUpdates" { self.poll_timeout + 5 } else { 10 }.to_string();
        answer_of(&self.curl(&["-X", "POST", "-H", "Content-Type: application/json", "--max-time", &max_time], &config)?)
    }
}

/// Telegram's answer, or what was wrong, in words of ours: its own could repeat what it was sent.
fn answer_of(stdout: &[u8]) -> Result<serde_json::Value, ChatError> {
    if stdout.iter().all(u8::is_ascii_whitespace) {
        return Err(ChatError::Network("Telegram did not answer".into()));
    }
    let resp: serde_json::Value = serde_json::from_slice(stdout).map_err(|_| ChatError::Provider("the answer could not be read".into()))?;
    if resp["ok"].as_bool() == Some(true) {
        return Ok(resp);
    }
    Err(match resp["error_code"].as_u64().unwrap_or(0) {
        429 => ChatError::RateLimited(resp["parameters"]["retry_after"].as_u64().unwrap_or(5)),
        // An unknown key is "Unauthorized", one that is no key at all "Not Found".
        401 | 404 => ChatError::Auth("Telegram does not know this key".into()),
        code => ChatError::Provider(format!("Telegram said no ({code})")),
    })
}

fn receipt_of(resp: &serde_json::Value) -> SendReceipt {
    let id = resp["result"]["message_id"].as_i64().unwrap_or(0);
    SendReceipt {
        message: MessageRef { provider: "telegram".into(), id: id.to_string() },
        timestamp_ms: chrono::Utc::now().timestamp_millis(),
    }
}

impl ChatProvider for TelegramProvider {
    fn id(&self) -> &'static str { "telegram" }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            ingress: IngressMode::Polling,
            media: true,
            voice: true,
            reactions: true,
            typing: true,
            threads: false,
            groups: true,
            channels: true,
            read_receipts: false,
            edits: false,
            deletes: false,
        }
    }

    fn connect(&mut self) -> Result<(), ChatError> {
        // Verify token by calling getMe
        self.api_call("getMe", &serde_json::json!({}))?;
        if !self.began {
            if self.tells_missed {
                self.look_for_missed()?;
            }
            // The last message alone, which lets go of all before it. By Telegram's count, not by a clock.
            self.last_update_id = self.waiting(-1)?.last().and_then(|u| u["update_id"].as_i64()).unwrap_or(0);
            self.began = true;
        }
        tracing::info!("Telegram bot connected");
        self.health = ProviderHealth::Connected;
        Ok(())
    }

    fn disconnect(&mut self) -> Result<(), ChatError> {
        self.health = ProviderHealth::Disconnected;
        Ok(())
    }

    fn health(&self) -> ProviderHealth {
        self.health
    }

    fn poll(&mut self) -> Result<Vec<InboundEvent>, ChatError> {
        if let Some(missed) = self.missed.take() {
            return Ok(vec![InboundEvent::Message(missed)]);
        }
        let body = serde_json::json!({
            "offset": self.last_update_id + 1,
            "timeout": self.poll_timeout,
            "allowed_updates": WANTED,
        });

        let resp = self.api_call("getUpdates", &body)?;

        let updates = resp.get("result")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut events = Vec::new();

        for update in &updates {
            let update_id = update.get("update_id").and_then(|v| v.as_i64()).unwrap_or(0);
            // Not the highest: after a quiet week Telegram may count on from anywhere.
            self.last_update_id = update_id;

            // Handle message
            if let Some(message) = update.get("message") {
                if let Some(event) = parse_telegram_message(message, &self.listen, update_id) {
                    events.push(event);
                }
            }
        }

        Ok(events)
    }

    fn outbound(&self) -> Option<std::sync::Arc<dyn Outbound>> {
        // Sending is one Bot API call with the token: a second instance does it from any thread.
        let sender = TelegramProvider::listening(self.bot_token.clone(), self.listen.clone(), self.poll_timeout).at(&self.api);
        Some(std::sync::Arc::new(Locked(std::sync::Mutex::new(sender))))
    }

    fn pieces(&self, text: &str) -> Vec<String> {
        super::telegram_text::messages(text)
    }

    fn send(
        &mut self,
        target: &ConversationRef,
        msg: &OutboundMessage,
    ) -> Result<SendReceipt, ChatError> {
        let chat_id = &target.id;

        match &msg.content {
            OutboundContent::Text(text) => {
                let mut sent = Err(ChatError::Provider("nothing to send".into()));
                for (n, piece) in super::telegram_text::messages(text).iter().enumerate() {
                    // Plain text, and no preview: Telegram would fetch every address in it.
                    let mut body = serde_json::json!({
                        "chat_id": chat_id,
                        "text": piece,
                        "link_preview_options": { "is_disabled": true },
                    });
                    if let (0, Some(reply_to)) = (n, &msg.reply_to) {
                        body["reply_to_message_id"] = serde_json::json!(reply_to.id.parse::<i64>().unwrap_or(0));
                    }
                    sent = Ok(receipt_of(&self.api_call("sendMessage", &body)?));
                }
                sent
            }
            OutboundContent::Voice { path } => {
                self.send_form("sendVoice", &[format!("chat_id={chat_id}"), format!("voice=@{path}")])
            }
            OutboundContent::Image { path, caption } => {
                let mut fields = vec![format!("chat_id={chat_id}"), format!("photo=@{path}")];
                fields.extend(caption.as_ref().map(|c| format!("caption={c}")));
                self.send_form("sendPhoto", &fields)
            }
            OutboundContent::Reaction { target, emoji } => {
                self.send_reaction(target, emoji)?;
                Ok(SendReceipt {
                    message: target.clone(),
                    timestamp_ms: chrono::Utc::now().timestamp_millis(),
                })
            }
            _ => Err(ChatError::Unsupported),
        }
    }

    fn send_typing(&mut self, target: &ConversationRef) -> Result<(), ChatError> {
        let body = serde_json::json!({
            "chat_id": target.id,
            "action": "typing",
        });
        self.api_call("sendChatAction", &body)?;
        Ok(())
    }

    fn send_reaction(&mut self, target: &MessageRef, emoji: &str) -> Result<(), ChatError> {
        let body = serde_json::json!({
            "chat_id": self.chat_id(),
            "message_id": target.id.parse::<i64>().unwrap_or(0),
            "reaction": [{"type": "emoji", "emoji": emoji}],
        });
        self.api_call("setMessageReaction", &body)?;
        Ok(())
    }

    fn download_media(&mut self, media: &MediaRef) -> Result<Vec<u8>, ChatError> {
        // Step 1: getFile to get file_path
        let body = serde_json::json!({ "file_id": media.id });
        let resp = self.api_call("getFile", &body)?;

        let file_path = resp.get("result")
            .and_then(|r| r.get("file_path"))
            .and_then(|p| p.as_str())
            .ok_or_else(|| ChatError::Provider("no file_path in response".into()))?;

        // Step 2: Download the file
        let file = self.curl(&["-f", "--max-time", "30"], &self.address(&format!("file/bot{}/{file_path}", self.bot_token)))?;
        if file.is_empty() {
            return Err(ChatError::Network("the file did not come".into()));
        }
        Ok(file)
    }
}

/// What a person can send that is not modelled here: heard, so that it can be answered.
const NOT_READ: &[&str] = &["video", "video_note", "audio", "animation", "contact", "poll", "venue", "dice", "story"];

/// Signs that a message is not what this person wrote just now: changed since, sent through another bot,
/// or sent in somebody's name. Nobody hears of it.
const NOT_THEIR_WORDS: &[&str] = &["edit_date", "via_bot", "sender_chat", "sender_business_bot"];
/// Signs that it was written elsewhere and passed on.
const PASSED_ON: &[&str] = &["forward_origin", "forward_date", "forward_from", "forward_from_chat", "forward_sender_name"];

/// Parse a Telegram message object into an InboundEvent.
fn parse_telegram_message(
    message: &serde_json::Value,
    listen: &Listen,
    update_id: i64,
) -> Option<InboundEvent> {
    let chat = message.get("chat")?;
    let chat_id = chat.get("id").and_then(|v| v.as_i64())?.to_string();

    // Security: nobody else is heard, and nothing about them is written down.
    if !listen.takes(&chat_id, chat) {
        tracing::debug!("a message from another Telegram chat was dropped");
        return None;
    }

    let has = |signs: &[&str]| signs.iter().any(|sign| message.get(*sign).is_some());
    if has(NOT_THEIR_WORDS) {
        return None;
    }
    let passed_on = has(PASSED_ON);

    let from = message.get("from")?;
    let sender_id = from.get("id").and_then(|v| v.as_i64())?.to_string();
    let first_name = from.get("first_name").and_then(|v| v.as_str()).unwrap_or("Unknown");
    let last_name = from.get("last_name").and_then(|v| v.as_str()).unwrap_or("");
    let display_name = if last_name.is_empty() {
        first_name.to_string()
    } else {
        format!("{first_name} {last_name}")
    };
    let is_bot = from.get("is_bot").and_then(|v| v.as_bool()).unwrap_or(false);

    let message_id = message.get("message_id").and_then(|v| v.as_i64())?;
    let timestamp = message.get("date").and_then(|v| v.as_i64()).unwrap_or(0) * 1000;

    // Determine conversation kind from chat type
    // Unknown or missing is not private: only a chat Telegram calls private is a direct message.
    let chat_type = chat.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let kind = match chat_type {
        "private" => ConversationKind::Direct,
        "channel" => ConversationKind::Channel,
        _ => ConversationKind::Group,
    };
    let title = chat.get("title").and_then(|v| v.as_str()).map(|s| s.to_string());

    // Parse content
    let content = if passed_on {
        MessageContent::Forwarded
    } else if let Some(voice) = message.get("voice") {
        let file_id = voice.get("file_id").and_then(|v| v.as_str())?;
        let duration = voice.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
        MessageContent::Voice {
            media: MediaRef {
                provider: "telegram".into(),
                id: file_id.to_string(),
                mime_type: Some("audio/ogg".into()),
                size_bytes: voice.get("file_size").and_then(|v| v.as_u64()),
                filename: None,
            },
            duration_ms: Some(duration * 1000),
        }
    } else if let Some(photo) = message.get("photo").and_then(|v| v.as_array()) {
        // Take the largest photo
        let largest = photo.last()?;
        let file_id = largest.get("file_id").and_then(|v| v.as_str())?;
        let caption = message.get("caption").and_then(|v| v.as_str()).map(|s| s.to_string());
        MessageContent::Image {
            media: MediaRef {
                provider: "telegram".into(),
                id: file_id.to_string(),
                mime_type: Some("image/jpeg".into()),
                size_bytes: largest.get("file_size").and_then(|v| v.as_u64()),
                filename: None,
            },
            caption,
        }
    } else if let Some(doc) = message.get("document") {
        let file_id = doc.get("file_id").and_then(|v| v.as_str())?;
        let caption = message.get("caption").and_then(|v| v.as_str()).map(|s| s.to_string());
        MessageContent::File {
            media: MediaRef {
                provider: "telegram".into(),
                id: file_id.to_string(),
                mime_type: doc.get("mime_type").and_then(|v| v.as_str()).map(|s| s.to_string()),
                size_bytes: doc.get("file_size").and_then(|v| v.as_u64()),
                filename: doc.get("file_name").and_then(|v| v.as_str()).map(|s| s.to_string()),
            },
            caption,
        }
    } else if let Some(loc) = message.get("location") {
        let lat = loc.get("latitude").and_then(|v| v.as_f64())?;
        let lon = loc.get("longitude").and_then(|v| v.as_f64())?;
        MessageContent::Location { lat, lon, label: None }
    } else if let Some(text) = message.get("text").and_then(|v| v.as_str()) {
        if text.is_empty() {
            return None;
        }
        MessageContent::Text { text: text.to_string() }
    } else if let Some(sticker) = message.get("sticker") {
        let file_id = sticker.get("file_id").and_then(|v| v.as_str())?;
        MessageContent::Sticker {
            media: MediaRef {
                provider: "telegram".into(),
                id: file_id.to_string(),
                mime_type: Some("image/webp".into()),
                size_bytes: sticker.get("file_size").and_then(|v| v.as_u64()),
                filename: None,
            },
        }
    } else if let Some(kind) = NOT_READ.iter().find(|kind| message.get(**kind).is_some()) {
        MessageContent::Unsupported { kind: kind.to_string() }
    } else {
        return None; // A notice of Telegram's own (a pinned message, a new title): nobody sent it.
    };

    // Check if bot was mentioned (in group chats)
    let mentions_ai = message.get("entities")
        .and_then(|v| v.as_array())
        .map(|entities| {
            entities.iter().any(|e| {
                e.get("type").and_then(|t| t.as_str()) == Some("mention") ||
                e.get("type").and_then(|t| t.as_str()) == Some("bot_command")
            })
        })
        .unwrap_or(false);

    // Check reply_to
    let reply_to = message.get("reply_to_message")
        .and_then(|r| r.get("message_id"))
        .and_then(|m| m.as_i64())
        .map(|id| MessageRef {
            provider: "telegram".into(),
            id: id.to_string(),
        });

    Some(InboundEvent::Message(InboundMessage {
        event_id: update_id.to_string(),
        conversation: ConversationRef {
            provider: "telegram".into(),
            kind,
            id: chat_id,
            parent_id: None,
            title,
        },
        message: MessageRef {
            provider: "telegram".into(),
            id: message_id.to_string(),
        },
        sender: ActorRef {
            id: sender_id,
            display_name,
            is_bot,
        },
        timestamp_ms: timestamp,
        content,
        reply_to,
        mentions_ai,
        raw: (!passed_on).then(|| message.to_string()),
    }))
}

/// A value for a curl config file's double-quoted string: backslashes and quotes escaped, and no
/// raw line breaks, which would end the line.
fn curl_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod curl_tests {
    use super::curl_quote;

    #[test]
    fn a_value_cannot_end_its_line_or_its_string() {
        assert_eq!(curl_quote(r#"{"text":"a\"b"}"#), r#"{\"text\":\"a\\\"b\"}"#);
        assert_eq!(curl_quote("line\nurl = \"evil\""), r#"line\nurl = \"evil\""#);
    }
}
