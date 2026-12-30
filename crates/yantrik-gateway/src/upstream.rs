//! Sending the rewritten request to the account, with its key. The only place a key is used.

use std::io::Read;
use std::time::Duration;

use yantrik_ml::provider::pool::headers::{observe, Observed};

/// What came back: the status, its content type, and the body as it arrives.
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    /// The wait the provider named on a 429, 503 or 529 (`retry-after`, else `ratelimit-reset`);
    /// none on any other status, or when it named none the gateway can use.
    pub retry_after: Option<Duration>,
    /// What the account's rate-limit headers said of its tokens, whatever the status: the count
    /// the ledger of the minute may believe ([`crate::pace`]). Numbers only, never the header text.
    pub observed: Observed,
    pub body: Box<dyn Read + Send>,
}

/// Why nothing came back, as a code for the log and a sentence for the harness. Never the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreachable {
    pub code: &'static str,
    pub message: String,
}

pub trait Upstream: Send + Sync {
    /// POST `body` to `<base_url>/chat/completions` with `key` as a bearer token.
    fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable>;

    /// The account's search (#2121): the same POST, for at most `within`, reading at most `most` bytes of the answer. A fake answers
    /// as it does for a chat.
    fn search(&self, base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<crate::account_search_http::Answered, Unreachable> {
        let _ = within;
        let reply = self.chat(base_url, key, body)?;
        Ok(crate::account_search_http::Answered { status: reply.status, retry_after: reply.retry_after, body: crate::account_search_http::read_capped(reply.body, most)? })
    }

    /// The search at Claude (#2121, step 2): the native API, `<base_url>/messages`, the key in `x-api-key`. A fake has none unless it says.
    fn search_native(&self, base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<crate::account_search_http::Answered, Unreachable> {
        let _ = (base_url, key, body, within, most);
        Err(Unreachable { code: "unreachable", message: "The search could not be reached.".into() })
    }

    /// Sit out a wait the provider named. A fake overrides it to record the wait instead.
    fn wait(&self, d: Duration) {
        crate::interrupt::wait(d)
    }
}

/// The real one: ureq, honouring the proxy the shell runs behind.
#[derive(Default)]
pub struct Http {
    /// Where a native call to Anthropic's own API goes: the real transport unless a test puts a stand-in behind the gateway.
    wire: Option<std::sync::Arc<dyn crate::messages::Wire>>,
}

impl Http {
    #[cfg(test)]
    pub(crate) fn behind(wire: std::sync::Arc<dyn crate::messages::Wire>) -> Http {
        Http { wire: Some(wire) }
    }
}

impl crate::Gateway {
    /// One send to `target`'s account, the way that account's entry says (#2110): the same call from any place that sends.
    pub(crate) fn send_to(&self, target: &crate::policy::Target, body: &[u8]) -> Result<Reply, Unreachable> {
        crate::interrupt::note_old_way(target.way == crate::messages::Way::ChatCompletions);
        self.upstream.chat(&target.base_url, target.key.as_deref(), body)
    }
}

/// The account's host as a mind may read it in an error: never a part of the sign-in details,
/// query or fragment (`yantrik_shown_address`, review of #856). "its provider" when the host
/// cannot be told from those details.
pub(crate) fn shown(url: &str) -> String {
    host(url)
}

fn host(url: &str) -> String {
    match yantrik_shown_address::shown_host(url) {
        host if host.is_empty() => "its provider".to_string(),
        host => host,
    }
}

impl Upstream for Http {
    fn search_native(&self, base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<crate::account_search_http::Answered, Unreachable> {
        crate::account_search_http::post_native(base_url, key, body, within, most)
    }

    fn search(&self, base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<crate::account_search_http::Answered, Unreachable> {
        crate::account_search_http::post(base_url, key, body, within, most)
    }

    fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        // An account at Anthropic's own address is spoken to in its native API (#2110), unless switched back.
        // The blocks are the harness's own, by its grant: the running turn's agent is empty outside a turn.
        let grant = crate::interrupt::harness().unwrap_or_default();
        let native = crate::messages::Ctx { old_way: crate::messages::old_way_set(crate::interrupt::old_way()), kept: crate::messages::shared(), grant: &grant, refused: crate::messages::shared_refused(), drops: crate::interrupt::thinking_counter(), beat: crate::messages::BEAT_GAP };
        let real = crate::messages::Ureq;
        let wire: &dyn crate::messages::Wire = self.wire.as_deref().unwrap_or(&real);
        if let Some(answer) = crate::messages::chat(wire, &native, base_url, key, body) {
            return answer;
        }
        let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
        let cut = crate::interrupt::sockets();
        let stopped = || Unreachable { code: "cancelled", message: "The call was stopped.".into() };
        if cut.is_cut() {
            return Err(stopped());
        }
        // A fresh connector per send. A pooled socket must never move to
        // another turn while the first turn still has a shutdown handle.
        let config = ureq::config::Config::builder()
            .timeout_resolve(Some(Duration::from_secs(3)))
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_idle_connections(0)
            .build();
        // This send's own sockets: Stop and Private cut them with the call, and a quiet or cut answer
        // can be ended on the provider side without closing the harness's connection.
        let upstream_cut = crate::interrupt::upstream_flag();
        let agent = yantrik_ml::interruptible_http(config, &upstream_cut);
        let mut req = agent.post(&url).header("Content-Type", "application/json").header("Accept", "application/json, text/event-stream");
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            req = req.header("Authorization", format!("Bearer {k}"));
        }
        let r = req.send(body).map_err(|_| {
            if cut.is_cut() { stopped() } else {
                Unreachable { code: "unreachable", message: format!("Could not reach {}.", host(base_url)) }
            }
        })?;
        let status = r.status().as_u16();
        let header = |name: &str| r.headers().get(name).and_then(|v| v.to_str().ok());
        Ok(Reply {
            status,
            content_type: header("content-type").unwrap_or("application/json").to_string(),
            retry_after: matches!(status, 429 | 503 | 529)
                .then(|| crate::wait::named_wait(header("retry-after"), header("ratelimit-reset"))).flatten(),
            observed: observe(|name| header(name).map(str::to_string)),
            body: Box::new(r.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review of #856: "Could not reach …" goes back to the mind that asked, and names the
    /// account's host only as it may be drawn.
    #[test]
    fn could_not_reach_never_names_a_part_of_the_sign_in_details() {
        assert_eq!(host("https://user:pw@aig.example/v1?api-key=x#f"), "aig.example");
        assert_eq!(host("http://u@127.0.0.1:11434/v1"), "127.0.0.1:11434");
        assert_eq!(host("http://u:p@[::1]:4000/v1"), "[::1]:4000");
        assert_eq!(host("https://user:p/w@aig.example/v1"), "its provider");
        assert_eq!(host("https://aig.example/a@b"), "its provider");
        // Through the real send: the address does not parse, so nothing is sent, and the
        // sentence the mind reads does not say "user:p".
        let err = Http::default().chat("https://user:p/w@aig.example/v1", None, b"{}").err().expect("not sent");
        assert!(err.message.starts_with("Could not reach its provider"), "{}", err.message);
        for secret in ["user", "p/w", "u:p"] {
            assert!(!err.message.contains(secret), "{}", err.message);
        }
    }
}
