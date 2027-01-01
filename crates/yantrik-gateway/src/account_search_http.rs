//! The account's search request on the wire (#2121): a time limit of its own and a most it reads. The only other place a key is used
//! besides [`crate::upstream`], and the same rules: no redirect, no pooled socket.

use std::io::Read;
use std::time::Duration;

use crate::upstream::Unreachable;

/// The most the whole request takes, connecting, waiting and reading.
pub const WITHIN: Duration = Duration::from_secs(20);

/// What came back: its status and at most [`crate::account_search::MOST_BYTES`] of its body.
pub struct Answered {
    pub status: u16,
    pub body: Vec<u8>,
    /// The wait a 429 named (`retry-after`, else `ratelimit-reset`).
    pub retry_after: Option<Duration>,
}

/// `reader` up to the most: more than that is an answer that is not taken.
pub(crate) fn read_capped(reader: impl Read, most: u64) -> Result<Vec<u8>, Unreachable> {
    let mut body = Vec::new();
    reader.take(most + 1).read_to_end(&mut body).map_err(|_| Unreachable { code: "unreadable", message: "The answer could not be read.".into() })?;
    if body.len() as u64 > most {
        return Err(Unreachable { code: "too_big", message: "The answer was larger than is read.".into() });
    }
    Ok(body)
}

/// POST `body` to `<base_url>/chat/completions` with `key`, for at most `within` in all.
pub(crate) fn post(base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<Answered, Unreachable> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let headers: Vec<(&str, String)> = key.filter(|k| !k.is_empty()).map(|k| ("Authorization", format!("Bearer {k}"))).into_iter().collect();
    post_to(&url, &headers, body, within, most)
}

/// POST `body` to `<base_url>/messages` the way Anthropic's native API is spoken to: the key in `x-api-key` and the version named.
pub(crate) fn post_native(base_url: &str, key: Option<&str>, body: &[u8], within: Duration, most: u64) -> Result<Answered, Unreachable> {
    let url = format!("{}/messages", base_url.trim_end_matches('/'));
    let mut headers = vec![("anthropic-version", crate::account_search_claude::ANTHROPIC_VERSION.to_string())];
    headers.extend(key.filter(|k| !k.is_empty()).map(|k| ("x-api-key", k.to_string())));
    post_to(&url, &headers, body, within, most)
}

/// POST `body` to `url` with `headers`, for at most `within` in all.
fn post_to(url: &str, headers: &[(&str, String)], body: &[u8], within: Duration, most: u64) -> Result<Answered, Unreachable> {
    let cut = crate::interrupt::upstream_flag();
    let config = ureq::config::Config::builder()
        .timeout_global(Some(within))
        .timeout_connect(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_idle_connections(0)
        .build();
    // This send's own sockets: a Stop, Private mode or a shell that has gone away close them, as they close a chat's.
    let agent = yantrik_ml::interruptible_http(config, &cut);
    let mut req = agent.post(url).header("Content-Type", "application/json").header("Accept", "application/json");
    for (name, value) in headers {
        req = req.header(*name, value);
    }
    let slow = |e: &ureq::Error| matches!(e, ureq::Error::Timeout(_));
    let unreachable = |slow: bool| match (cut.is_cut(), slow) {
        (true, _) => Unreachable { code: "cancelled", message: "The search was stopped.".into() },
        (_, true) => Unreachable { code: "timed_out", message: "The search took too long.".into() },
        _ => Unreachable { code: "unreachable", message: "The search could not be reached.".into() },
    };
    if cut.is_cut() {
        return Err(unreachable(false));
    }
    let response = req.send(body).map_err(|e| unreachable(slow(&e)))?;
    let status = response.status().as_u16();
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let retry_after = (status == 429).then(|| crate::wait::named_wait(header("retry-after").as_deref(), header("ratelimit-reset").as_deref())).flatten();
    let mut reader = response.into_body().into_reader();
    let body = read_capped(&mut reader, most).map_err(|e| if e.code == "too_big" { e } else { unreachable(true) })?;
    Ok(Answered { status, body, retry_after })
}

/// Run `send`, the account's request, while this call's client is looked after: a client that has gone away (the shell stopped waiting:
/// a Stop, Plan mode, a lock, the end of the turn) or Private mode turned on ends the request at the account, at once.
pub(crate) fn watched<T>(stopped: &(dyn Fn() -> bool + Sync), send: impl FnOnce() -> T) -> T {
    let call = crate::interrupt::current();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if stopped() || call.as_ref().is_some_and(|c| !c.connected()) {
                    if let Some(c) = &call {
                        c.cut_upstream();
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let out = send();
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        out
    })
}
