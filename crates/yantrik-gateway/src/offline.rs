//! The gateway's side of [`yantrik_offline`]: a call that could not be made, while the machine is offline and the
//! model is neither here nor at home, answers with the one plain sentence and not with an address.

use yantrik_offline::{is_offline, sentence, CODE};

use crate::upstream::{Reply, Unreachable, Upstream};

/// An upstream that says [`yantrik_offline::SAYS`] for a call that could not be made while the machine is offline.
pub struct WhenOffline<U> {
    pub inner: U,
    /// Whether the desktop does plain commands with no mind right now (the direct lane is in, and its switch is on).
    pub plain_commands: fn() -> bool,
}

impl<U: Upstream> Upstream for WhenOffline<U> {
    fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        self.inner.chat(base_url, key, body).map_err(|u| {
            // "cancelled" is the person's own press, not the network.
            match (u.code == "unreachable").then(|| sentence(is_offline(), base_url, (self.plain_commands)())).flatten() {
                Some(message) => Unreachable { code: CODE, message },
                None => u,
            }
        })
    }

    fn wait(&self, d: std::time::Duration) {
        self.inner.wait(d)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_offline::{set_online, PLAIN_COMMANDS, SAYS};

    struct Down(&'static str);
    impl Upstream for Down {
        fn chat(&self, _: &str, _: Option<&str>, _: &[u8]) -> Result<Reply, Unreachable> {
            Err(Unreachable { code: self.0, message: "Could not reach api.groq.com.".into() })
        }
    }

    /// One test holds the shared reading: `SEEN` is the whole process's.
    #[test]
    fn the_upstream_says_it_only_when_the_call_could_not_be_made_and_the_machine_is_offline() {
        let say = |code, url: &str, plain: bool| WhenOffline { inner: Down(code), plain_commands: if plain { || true } else { || false } }.chat(url, None, b"").err().unwrap();
        // Not read yet: as it was.
        assert_eq!(say("unreachable", "https://api.groq.com/v1", false).code, "unreachable");
        set_online(true);
        assert_eq!(say("unreachable", "https://api.groq.com/v1", false).message, "Could not reach api.groq.com.");
        set_online(false);
        let u = say("unreachable", "https://api.groq.com/v1", false);
        assert_eq!((u.code, u.message.as_str()), (CODE, SAYS));
        assert_eq!(say("cancelled", "https://api.groq.com/v1", false).code, "cancelled", "a press is not the network");
        assert_eq!(say("unreachable", "http://127.0.0.1:11434/v1", false).code, "unreachable");
        assert!(say("unreachable", "https://api.groq.com/v1", true).message.ends_with(PLAIN_COMMANDS));
        set_online(true);
    }
}
