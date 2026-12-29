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
    let config = ureq::config::Config::builder()
        .timeout_global(Some(within))
        .timeout_connect(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_idle_connections(0)
        .build();
    let agent: ureq::Agent = config.into();
    let mut req = agent.post(&url).header("Content-Type", "application/json").header("Accept", "application/json");
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        req = req.header("Authorization", format!("Bearer {k}"));
    }
    let slow = |e: &ureq::Error| matches!(e, ureq::Error::Timeout(_));
    let unreachable = |slow: bool| Unreachable {
        code: if slow { "timed_out" } else { "unreachable" },
        message: if slow { "The search took too long.".into() } else { "The search could not be reached.".into() },
    };
    let response = req.send(body).map_err(|e| unreachable(slow(&e)))?;
    let status = response.status().as_u16();
    let mut reader = response.into_body().into_reader();
    let body = read_capped(&mut reader, most).map_err(|e| if e.code == "too_big" { e } else { unreachable(true) })?;
    Ok(Answered { status, body })
}
