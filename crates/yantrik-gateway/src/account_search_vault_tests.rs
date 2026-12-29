//! The vault is read outside the room's lock (#2121, round 3): a search that waits for the key must not hold up the others.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use crate::account_search_serve::SHELL;
use crate::http::Request;
use crate::log::CallLog;
use crate::policy::{Refusal, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tokens::{Grant, Tokens};
use crate::upstream::Http;

/// Finding the account waits (as a vault on a locked screen does) the first time, and answers at once after.
struct Waiting {
    asked: AtomicUsize,
    inside: Arc<AtomicBool>,
    release: Mutex<Receiver<()>>,
}

impl Accounts for Waiting {
    fn models(&self) -> Vec<ModelInfo> {
        Vec::new()
    }
    fn target(&self, account: &str, _: &str) -> Result<Target, Refusal> {
        Err(Refusal::new(404, "account_not_found", format!("There is no account `{account}`.")))
    }
    fn private_mode(&self) -> bool {
        false
    }
    fn search_account(&self) -> Result<Target, Refusal> {
        if self.asked.fetch_add(1, Ordering::SeqCst) == 0 {
            self.inside.store(true, Ordering::SeqCst);
            let _ = self.release.lock().unwrap().recv_timeout(Duration::from_secs(10));
        }
        Err(Refusal::new(404, "no_search_account", "none"))
    }
}

fn search(g: &Gateway) -> u16 {
    let req = Request { method: "POST".into(), path: "/v1/search".into(), headers: vec![], body: json!({ "words": "next full moon" }).to_string().into_bytes() };
    let mut out = Vec::new();
    g.search_within(&Grant { harness: SHELL.into(), private_context: true }, &req, Duration::from_secs(1), &mut out);
    String::from_utf8(out).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
fn a_search_that_waits_for_the_vault_does_not_hold_up_another() {
    let (release, wait) = channel();
    let inside = Arc::new(AtomicBool::new(false));
    let g = Arc::new(Gateway {
        tokens: Arc::new(Tokens::in_memory()),
        accounts: Arc::new(Waiting { asked: AtomicUsize::new(0), inside: inside.clone(), release: Mutex::new(wait) }),
        upstream: Arc::new(Http::default()),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(), params_refused: Default::default(), health: Default::default(), holds: Default::default(), ahead: Default::default(),
    });
    let first = {
        let g = g.clone();
        std::thread::spawn(move || search(&g))
    };
    while !inside.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let (done, second) = channel();
    {
        let g = g.clone();
        std::thread::spawn(move || {
            let _ = done.send(search(&g));
        });
    }
    let second = second.recv_timeout(Duration::from_secs(3));
    let _ = release.send(());
    assert_eq!(second, Ok(404), "the second search waited for the first one's read of the vault");
    assert_eq!(first.join().unwrap(), 404);
}
