//! The account's own search, round 2 (#2121), against the stand-in for Groq: where the key may go, the rest after a 429, room taken in one
//! step, and a running request that is cut when it is no longer wanted.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use serde_json::json;
use yantrik_ml::model_caps::Reasoning;

use crate::account_search::as_groq;
use crate::account_search_tests::{desk, reply, result, said, served, the_shell_asks, Groq, Shop};
use crate::policy::{Sharing, Target};

fn target(base: &str, name: &str) -> Target {
    Target { way: Default::default(),
        account: "mine".into(), model: "x".into(), base_url: base.into(), key: Some("k".into()), reasoning: Reasoning::None, efforts: vec![], local: false,
        forwards: false, sharing: Sharing::Share, unasked: false, provider: name.into(), tight: false,
    }
}

#[test]
fn the_key_goes_only_to_groqs_own_address_over_https_and_the_card_says_groq_whatever_the_account_is_called() {
    for base in ["https://api.groq.com/openai/v1", "https://api.groq.com/openai/v1/", "https://API.GROQ.COM/openai/v1"] {
        let t = as_groq(target(base, "My fast thing")).unwrap_or_else(|e| panic!("{base}: {e:?}"));
        assert_eq!(t.provider, "Groq", "{base}");
        assert!(t.base_url.starts_with("https://"), "{base}");
    }
    // A name made to look like Groq on the card is still named Groq, and nothing else is.
    assert_eq!(as_groq(target("https://api.groq.com/openai/v1", "Groq (free) — your key here\u{202e}")).unwrap().provider, "Groq");
    for base in [
        "http://api.groq.com/openai/v1",
        "https://api.groq.com.evil.example/openai/v1",
        "https://evil.example/api.groq.com",
        "https://api.groq.com@evil.example/openai/v1",
        "https://user:pw@api.groq.com/openai/v1",
        "https://api.groq.com:8443/openai/v1",
        "https://xapi.groq.com/openai/v1",
        "https://groq.com/openai/v1",
        "https://127.0.0.1/openai/v1",
        "http://127.0.0.1:8080/openai/v1",
        "ftp://api.groq.com/openai/v1",
        "api.groq.com",
        "",
    ] {
        assert!(as_groq(target(base, "Groq")).is_err(), "{base:?} must not get the key");
    }
}

fn busy(headers: &'static str) -> Groq {
    Groq::answering_with(429, json!({ "error": { "message": "CANARY-THEIR-OWN-TEXT" } }).to_string().into_bytes(), Duration::ZERO, headers)
}

#[test]
fn after_a_429_the_account_rests_for_the_time_groq_names_and_the_next_search_goes_to_the_engines_at_once() {
    let groq = busy("Retry-After: 120\r\n");
    let d = desk(Shop::at(&groq));
    assert!(d.gateway.search_source().is_some());
    let first = the_shell_asks(&d, "next full moon");
    assert_eq!(first.0, 429, "{first:?}");
    assert_eq!(groq.seen().len(), 1);
    assert!(d.gateway.search_source().is_none(), "no source while it rests: the shell goes to the engines at once");
    let rest = d.gateway.holds.refusing("groq").expect("the account rests");
    assert!(rest > Duration::from_secs(100) && rest <= Duration::from_secs(120), "{rest:?}");
    let second = the_shell_asks(&d, "next full moon");
    assert_eq!(second.0, 429, "{second:?}");
    assert_eq!(groq.seen().len(), 1, "the account was not asked again while it rests");
    assert!(!said(&second).contains("CANARY"));
}

#[test]
fn a_429_that_names_no_time_rests_a_while_too_and_an_answer_does_not_rest() {
    let groq = busy("");
    let d = desk(Shop::at(&groq));
    assert_eq!(the_shell_asks(&d, "a").0, 429);
    assert!(d.gateway.search_source().is_none());
    let groq = Groq::with_results(json!([result("Moon", "https://moon.example/", "x")]));
    let d = desk(Shop::at(&groq));
    assert_eq!(the_shell_asks(&d, "a").0, 200);
    assert!(d.gateway.search_source().is_some() && d.gateway.holds.refusing("groq").is_none());
}

#[test]
fn room_and_setting_it_aside_are_one_step_so_a_day_of_one_is_given_to_one_search() {
    for round in 0..25 {
        let groq = Groq::answering(200, reply(json!([result("Moon", "https://moon.example/", "x")])).to_string().into_bytes(), Duration::from_millis(100));
        let mut shop = Shop::at(&groq);
        shop.day = Some(1);
        let d = Arc::new(desk(shop));
        let start = Arc::new(Barrier::new(8));
        let asks: Vec<_> = (0..8)
            .map(|_| {
                let (d, start) = (d.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    the_shell_asks(&d, "next full moon").0
                })
            })
            .collect();
        let statuses: Vec<u16> = asks.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(statuses.iter().filter(|s| **s == 200).count(), 1, "round {round}: {statuses:?}");
        assert_eq!(groq.seen().len(), 1, "round {round}: one request left for the account");
    }
}

/// A stand-in that takes a request and then says nothing, and notes when its connection is closed on it.
struct Silent {
    port: u16,
    closed: Arc<AtomicBool>,
    got: Arc<AtomicBool>,
}

impl Silent {
    fn new() -> Silent {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (closed, got) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (c, g) = (closed.clone(), got.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (c, g) = (c.clone(), g.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    g.store(true, Ordering::SeqCst);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
                    let until = Instant::now() + Duration::from_secs(15);
                    while Instant::now() < until {
                        match stream.read(&mut buf) {
                            Ok(0) => return c.store(true, Ordering::SeqCst),
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
                            Err(_) => return c.store(true, Ordering::SeqCst),
                            Ok(_) => {}
                        }
                    }
                    let _ = stream.write_all(b"");
                });
            }
        });
        Silent { port, closed, got }
    }

    fn shop(&self) -> Shop {
        let mut shop = Shop::at(&Groq::json(200, json!({})));
        shop.base = format!("http://127.0.0.1:{}/openai/v1", self.port);
        shop
    }

    fn waits_for_the_request(&self) {
        let until = Instant::now() + Duration::from_secs(5);
        while !self.got.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(self.got.load(Ordering::SeqCst), "the request reached the account");
    }

    fn is_cut_within(&self, secs: u64) -> bool {
        let until = Instant::now() + Duration::from_secs(secs);
        while !self.closed.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.closed.load(Ordering::SeqCst)
    }
}

#[test]
fn a_shell_that_stops_waiting_cuts_the_request_at_the_account_too() {
    let silent = Silent::new();
    let d = desk(silent.shop());
    let addr = served(&d);
    let (stop, token) = (Arc::new(AtomicBool::new(false)), d.shell.clone());
    let flag = stop.clone();
    let asked = std::thread::spawn(move || {
        let began = Instant::now();
        let out = crate::account_search_client::ask_at(&addr, &token, "next full moon", Duration::from_secs(25), &|| flag.load(Ordering::SeqCst));
        (out, began.elapsed())
    });
    silent.waits_for_the_request();
    stop.store(true, Ordering::SeqCst);
    let (out, took) = asked.join().unwrap();
    assert!(took < Duration::from_secs(3), "the shell waited {took:?} after a stop");
    assert!(out.unwrap_err().contains("stopped"));
    assert!(silent.is_cut_within(3), "the request at the account was not cut");
}

#[test]
fn private_mode_cuts_the_running_request_as_it_cuts_the_chats() {
    let silent = Silent::new();
    let d = desk(silent.shop());
    let addr = served(&d);
    let token = d.shell.clone();
    let asked = std::thread::spawn(move || {
        let began = Instant::now();
        let out = crate::account_search_client::ask_at(&addr, &token, "next full moon", Duration::from_secs(25), &|| false);
        (out, began.elapsed())
    });
    silent.waits_for_the_request();
    d.gateway.cancel_all();
    let (out, took) = asked.join().unwrap();
    assert!(took < Duration::from_secs(3), "the search went on for {took:?} after Private mode");
    assert!(out.is_err());
    assert!(silent.is_cut_within(3), "the request at the account was not cut");
}

#[test]
fn a_client_that_is_gone_cuts_the_request_at_the_account() {
    let silent = Silent::new();
    let d = desk(silent.shop());
    let addr = served(&d);
    let mut client = std::net::TcpStream::connect(&addr).unwrap();
    let body = json!({ "words": "next full moon" }).to_string();
    write!(client, "POST /v1/search HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", d.shell, body.len()).unwrap();
    silent.waits_for_the_request();
    drop(client);
    assert!(silent.is_cut_within(3), "the request at the account went on with nobody waiting for it");
}
