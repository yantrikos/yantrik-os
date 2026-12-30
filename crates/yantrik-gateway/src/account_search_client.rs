//! The shell's side of `POST /v1/search` (#2121): words in, results out, to the gateway on this machine and nowhere else.
//!
//! The shell asks with the token it holds as [`crate::SHELL`]. Whatever goes wrong comes back as a sentence the shell can say; a
//! sentence the gateway wrote, never the account's.

use std::io::Read as _;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use crate::account_search::Hit;
use crate::account_search_price::Press;

/// The gateway's reply is small (ten results at most); more than this is not read.
const MOST_BYTES: u64 = 64 * 1024;
/// The gateway has the account 20 seconds; a little more is the gateway's own time.
pub const WITHIN: Duration = Duration::from_secs(25);

/// Ask the gateway at its own address.
pub fn ask(token: &str, words: &str, stop: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    ask_at(crate::ADDR, token, words, WITHIN, stop)
}

/// [`ask`], saying that the person has answered "Only this time" to the question of a search that costs money (`paid`).
pub fn ask_paid(token: &str, words: &str, paid: Option<&Press>, bill: &AtomicU32, stop: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    ask_at_paid(crate::ADDR, token, words, paid, bill, WITHIN, stop)
}

/// [`ask`] at `addr` (a test serves a gateway on a port of its own).
pub fn ask_at(addr: &str, token: &str, words: &str, within: Duration, stop: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    ask_at_paid(addr, token, words, None, &AtomicU32::new(0), within, stop)
}

/// Send only the id of the pending press to the in-process gateway.
pub fn ask_at_paid(addr: &str, token: &str, words: &str, paid: Option<&Press>, bill: &AtomicU32, within: Duration, stop: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    let body = if let Some(press) = paid { json!({ "words": words, "press": press.id() }) } else { json!({ "words": words }) };
    let cut = std::sync::Arc::new(yantrik_ml::CutFlag::default());
    let config = ureq::config::Config::builder()
        .timeout_global(Some(within))
        .timeout_connect(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_idle_connections(0)
        // Loopback: never through a proxy.
        .proxy(None)
        .build();
    // This request's own sockets: when the shell no longer wants the answer (a Stop, Private mode, Plan mode, a lock) they are closed at once,
    // and the gateway, seeing its client gone, closes its request at the account.
    let agent = yantrik_ml::interruptible_http(config, &cut);
    // The request runs on a thread of its own, and this one looks, every 50 ms, whether it is still wanted.
    let sent = std::thread::scope(|scope| {
        let request = scope.spawn(|| {
            agent
                .post(&format!("http://{addr}/v1/search"))
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/json")
                .send(body.to_string().as_bytes())
                .map(|response| {
                    let status = response.status().as_u16();
                    let mut body = Vec::new();
                    let read = response.into_body().into_reader().take(MOST_BYTES + 1).read_to_end(&mut body);
                    (status, body, read)
                })
        });
        while !request.is_finished() {
            if stop() {
                cut.cut();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        request.join().unwrap_or_else(|_| Err(ureq::Error::ConnectionFailed))
    });
    if cut.is_cut() {
        return Err("the search was stopped".to_string());
    }
    let (status, body, read) = sent.map_err(|_| "the desktop's own gateway did not answer".to_string())?;
    read.map_err(|_| "the desktop's own gateway did not answer".to_string())?;
    let said: Value = serde_json::from_slice(&body[..body.len().min(MOST_BYTES as usize)]).unwrap_or(Value::Null);
    if let Some(cents) = said["cost_cents"].as_u64().and_then(|n| u32::try_from(n).ok()) {
        bill.store(cents, Ordering::Relaxed);
    }
    if status != 200 {
        let message = said["error"]["message"].as_str().filter(|_| body.len() as u64 <= MOST_BYTES).map(one_line).filter(|m| !m.is_empty());
        return Err(message.unwrap_or_else(|| "the desktop's own gateway could not run the search".to_string()));
    }
    let results = said["results"].as_array().ok_or("the desktop's own gateway gave no search results")?;
    Ok(results
        .iter()
        .filter_map(|r| Some(Hit { title: r["title"].as_str()?.to_string(), address: r["address"].as_str()?.to_string(), extract: r["extract"].as_str().unwrap_or_default().to_string(), page_age: r["page_age"].as_str().map(str::to_owned) }))
        .collect())
}

/// The gateway's sentence as one clean line of at most 300 characters (it names the person's own account, which they typed).
fn one_line(text: &str) -> String {
    yantrik_invisible::shown_text(text).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}
