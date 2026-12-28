//! What left this machine today, as one sentence (#1545).
//!
//! [`sentence`] is pure: the emails the person allowed today (from their spent `send_mail` grants,
//! one list of first names per email) and the connections the egress ledger counted today (host and
//! count). [`connections_today`] reads the ledger's per-day counts from the egress control socket
//! (`seen`), which only root and this desktop's owner may open; where it cannot be read the sentence
//! says what it knows (the emails) and the caller learns that connections are unknown.

/// The most names and hosts a sentence lists before it says how many more.
const LISTED: usize = 3;

/// "Priya", "Priya and Sam", "Priya, Sam and Lee", "Priya, Sam, Lee and 2 more".
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        many if many.len() <= LISTED => format!("{} and {}", many[..many.len() - 1].join(", "), many[many.len() - 1]),
        many => format!("{} and {} more", many[..LISTED].join(", "), many.len() - LISTED),
    }
}

/// A first name for a recipient: the display name's first word, or the address's local part up to its
/// first separator, capitalised. An address with neither gives the address as it is.
pub fn first_name(recipient: &str) -> String {
    let r = recipient.trim();
    let shown = r.split('<').next().filter(|_| r.contains('<')).map(|n| n.trim().trim_matches('"')).filter(|n| !n.is_empty());
    let word = match shown {
        Some(name) => name.split_whitespace().next().unwrap_or(name).to_string(),
        None => r.trim_matches(['<', '>']).split('@').next().unwrap_or(r).split(['.', '_', '-', '+']).next().unwrap_or(r).to_string(),
    };
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if !word.contains('@') && !word.is_empty() => c.to_uppercase().chain(chars).collect(),
        _ => r.to_string(),
    }
}

/// One thing that left as a message today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// A chat message; otherwise an email, or an event when `event` is set.
    pub chat: bool,
    /// A calendar event pushed to Google (the names hold where it went).
    pub event: bool,
    /// Whom it was for, by first name, when the receipt kept them.
    pub names: Vec<String>,
    /// A person pressed Allow on a card for it; otherwise the mode let it go (full bypass).
    pub asked: bool,
}

/// "2 emails, to Priya and Sam. You allowed them." for the sends of one kind, or nothing.
fn group(sends: &[&Sent], one: &str, many: &str) -> Option<String> {
    let n = sends.len();
    let mut names: Vec<String> = Vec::new();
    for name in sends.iter().flat_map(|s| &s.names) {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let asked = sends.iter().filter(|s| s.asked).count();
    let plural = n != 1;
    let said = match (asked, plural) {
        (0, false) => "It went without asking.",
        (0, true) => "They went without asking.",
        (a, _) if a == n && !plural => "You allowed it.",
        (a, _) if a == n => "You allowed them.",
        _ => "You allowed some; the rest went without asking.",
    };
    let to = if names.is_empty() { String::new() } else { format!(", to {}", list(&names)) };
    (n > 0).then(|| format!("{n} {}{to}. {said}", if plural { many } else { one }))
}

/// The sentence. `sends`: the emails and chat messages that left today. `connections`: each host with
/// the connections let through to it today (zero counts are ignored), or `None` when the egress ledger
/// could not be read: then the sentence says so and never claims "Nothing.".
pub fn sentence(sends: &[Sent], connections: Option<&[(String, u64)]>) -> String {
    let (events, rest): (Vec<&Sent>, Vec<&Sent>) = sends.iter().partition(|s| s.event);
    let (chats, mails): (Vec<&Sent>, Vec<&Sent>) = rest.into_iter().partition(|s| s.chat);
    let mut hosts: Vec<(String, u64)> = connections.unwrap_or_default().iter().filter(|(_, n)| *n > 0).cloned().collect();
    hosts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total: u64 = hosts.iter().map(|(_, n)| n).sum();
    let names: Vec<String> = hosts.iter().map(|(h, _)| h.clone()).collect();
    let net = (total > 0).then(|| format!("{total} {} to your model, at {}.", if total == 1 { "connection" } else { "connections" }, list(&names)));
    let said: Vec<String> = [group(&mails, "email", "emails"), group(&chats, "chat message", "chat messages"), group(&events, "event", "events")].into_iter().flatten().collect();
    let unread = connections.is_none().then_some("Its connections could not be read.");
    match (said.is_empty(), net) {
        (true, None) => unread.map_or("Nothing.".to_string(), |u| format!("No email or chat message left. {u}")),
        (true, Some(n)) => n,
        (false, None) => [said.join(" "), unread.unwrap_or_default().to_string()].join(" ").trim().to_string(),
        (false, Some(n)) => format!("{} \u{2026}and {n}", said.join(" ")),
    }
}

/// The address of the egress proxy's control socket.
const SOCKET: &str = "/run/yantrik-egress/control";

/// Connections let through today, per host, from the egress ledger. `None` when the socket cannot be
/// read: not answered is not the same as nothing.
pub fn connections_today(today: &str) -> Option<Vec<(String, u64)>> {
    connections_at(std::path::Path::new(SOCKET), today)
}

fn connections_at(socket: &std::path::Path, today: &str) -> Option<Vec<(String, u64)>> {
    counts(&egress_at(socket, "seen")?, today)
}

/// What the egress proxy says of itself (`status`: the mode, Private mode, the rules), as it answered. `None` when the socket cannot
/// be read: the proxy is not there, or does not answer in time.
pub fn egress_status() -> Option<serde_json::Value> {
    egress_at(std::path::Path::new(SOCKET), "status")
}

/// One request (`op`) to the proxy's control socket at `socket`, and its one line of answer. The one place the socket is read: the
/// ledger (`seen`) and the mode (`status`) go through it.
fn egress_at(socket: &std::path::Path, op: &str) -> Option<serde_json::Value> {
    let most = if op == "seen" { crate::egress_line::MOST_SEEN } else { crate::egress_line::MOST };
    let line = crate::egress_line::ask(socket, &serde_json::json!({ "op": op }).to_string(), crate::egress_line::TOTAL, most)?;
    serde_json::from_str(&line).ok()
}

/// The per-host counts for `today` in a `seen` answer.
fn counts(answer: &serde_json::Value, today: &str) -> Option<Vec<(String, u64)>> {
    let seen = answer["seen"].as_array().filter(|_| answer["ok"] == true)?;
    Some(seen.iter().filter_map(|s| Some((s["host"].as_str()?.to_string(), s["days"][today].as_u64().filter(|n| *n > 0)?))).collect())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, Write};

    use super::*;
    use serde_json::json;

    fn mail(to: &[&str], asked: bool) -> Sent {
        Sent { chat: false, event: false, names: to.iter().map(|s| s.to_string()).collect(), asked }
    }
    fn chat(asked: bool) -> Sent {
        Sent { chat: true, event: false, names: vec![], asked }
    }
    fn google() -> Sent {
        Sent { chat: false, event: true, names: vec!["Google Calendar".into()], asked: false }
    }
    fn net(rows: &[(&str, u64)]) -> Vec<(String, u64)> {
        rows.iter().map(|(h, n)| (h.to_string(), *n)).collect()
    }

    #[test]
    fn the_sentence_over_a_table() {
        type Case = (Vec<Sent>, Option<Vec<(String, u64)>>, &'static str);
        let none = || Some(vec![]);
        let cases: Vec<Case> = vec![
            (vec![], none(), "Nothing."),
            (vec![], Some(net(&[("a.example", 0)])), "Nothing."),
            (vec![], None, "No email or chat message left. Its connections could not be read."),
            (vec![mail(&["Priya"], true)], none(), "1 email, to Priya. You allowed it."),
            (vec![mail(&["Priya"], true)], None, "1 email, to Priya. You allowed it. Its connections could not be read."),
            (vec![mail(&["Priya"], true), mail(&["Priya", "Sam"], true)], none(), "2 emails, to Priya and Sam. You allowed them."),
            (vec![mail(&["A"], true), mail(&["B", "C", "D", "E"], true)], none(), "2 emails, to A, B, C and 2 more. You allowed them."),
            (vec![mail(&["Priya"], false)], none(), "1 email, to Priya. It went without asking."),
            (vec![mail(&["Priya"], true), mail(&["Sam"], false)], none(), "2 emails, to Priya and Sam. You allowed some; the rest went without asking."),
            (vec![chat(true)], none(), "1 chat message. You allowed it."),
            (vec![chat(false), chat(false)], none(), "2 chat messages. They went without asking."),
            (vec![mail(&["Priya"], true), chat(true)], none(), "1 email, to Priya. You allowed it. 1 chat message. You allowed it."),
            (vec![], Some(net(&[("ollama.com", 9)])), "9 connections to your model, at ollama.com."),
            (vec![], Some(net(&[("ollama.com", 1)])), "1 connection to your model, at ollama.com."),
            (vec![], Some(net(&[("b.example", 2), ("ollama.com", 7)])), "9 connections to your model, at ollama.com and b.example."),
            (vec![mail(&["Priya"], true)], Some(net(&[("ollama.com", 9)])), "1 email, to Priya. You allowed it. \u{2026}and 9 connections to your model, at ollama.com."),
            (vec![mail(&[], true)], none(), "1 email. You allowed it."),
            (vec![google()], none(), "1 event, to Google Calendar. It went without asking."),
            (vec![google(), google()], none(), "2 events, to Google Calendar. They went without asking."),
            (vec![mail(&["Priya"], true), google()], none(), "1 email, to Priya. You allowed it. 1 event, to Google Calendar. It went without asking."),
        ];
        for (sends, conns, want) in cases {
            assert_eq!(sentence(&sends, conns.as_deref()), want);
        }
    }

    #[test]
    fn a_first_name_comes_from_the_name_or_the_address() {
        for (given, want) in [("priya@example.com", "Priya"), ("Priya Rao <p.rao@example.com>", "Priya"), ("sam.lee@x.com", "Sam"), ("<lee_k@x.com>", "Lee"), ("", "")] {
            assert_eq!(first_name(given), want, "{given}");
        }
    }

    #[test]
    fn the_ledger_answer_is_read_for_the_day_and_a_bad_one_is_unknown() {
        let answer = json!({ "ok": true, "seen": [
            { "host": "ollama.com", "days": { "2026-12-06": 9, "2026-12-05": 4 } },
            { "host": "old.example", "days": { "2026-12-05": 2 } },
            { "host": "plain.example" } ] });
        assert_eq!(counts(&answer, "2026-12-06"), Some(vec![("ollama.com".to_string(), 9)]));
        assert_eq!(counts(&json!({ "ok": false }), "2026-12-06"), None);
        assert_eq!(counts(&json!("nope"), "2026-12-06"), None);
    }

    /// A stand-in for the proxy's control socket: answers each line it is asked with the line for its op.
    fn proxy(name: &str, answers: &[(&'static str, &str)]) -> std::path::PathBuf {
        let answers: Vec<(&'static str, String)> = answers.iter().map(|(o, a)| (*o, a.to_string())).collect();
        let dir = std::env::temp_dir().join(format!("yantrik-left-today-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("control");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
                let asked: serde_json::Value = serde_json::from_str(&line).unwrap();
                let op = asked["op"].as_str().unwrap_or_default().to_string();
                let answer = answers.iter().find(|(o, _)| *o == op).map_or(r#"{"ok":false}"#, |(_, a)| a.as_str());
                (&stream).write_all(format!("{answer}\n").as_bytes()).unwrap();
            }
        });
        path
    }

    /// The ledger and the mode are asked the one way: the same function reads the socket for `seen` and for `status`.
    #[test]
    fn the_proxys_status_and_its_ledger_are_read_by_the_one_function() {
        let socket = proxy("one", &[("status", r#"{"ok":true,"mode":"enforce"}"#), ("seen", r#"{"ok":true,"seen":[{"host":"ollama.com","days":{"2026-12-06":3}}]}"#)]);
        assert_eq!(egress_at(&socket, "status"), Some(json!({ "ok": true, "mode": "enforce" })));
        assert_eq!(connections_at(&socket, "2026-12-06"), Some(vec![("ollama.com".to_string(), 3)]));
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
    }

    /// As long as the proxy ever lets it grow: 4,096 destinations, each with 14 days (`yantrik-egress`, `ledger::MOST` and
    /// `DAYS_KEPT`). With the limit of `status` a few hundred were enough for "Its connections could not be read." (#2080).
    #[test]
    fn a_full_ledger_is_read_whole_and_a_status_that_long_is_not() {
        let days: serde_json::Map<String, serde_json::Value> = (1..=14).map(|d| (format!("2026-12-{d:02}"), json!(1_000_000))).collect();
        let seen: Vec<serde_json::Value> = (0..4096)
            .map(|i| json!({ "host": format!("a-rather-long-name-of-a-place-{i}.content.delivery.example.com"), "port": 443, "rule": "seeded from settings.yaml", "days": days }))
            .collect();
        let full = json!({ "ok": true, "seen": seen }).to_string();
        assert!(full.len() > crate::egress_line::MOST * 10 && full.len() < crate::egress_line::MOST_SEEN, "{}", full.len());
        let socket = proxy("full", &[("seen", &full), ("status", &full)]);
        let began = std::time::Instant::now();
        let read = connections_at(&socket, "2026-12-06").expect("the whole ledger");
        assert_eq!((read.len(), read[4095].1), (4096, 1_000_000), "in {:?}", began.elapsed());
        assert_eq!(egress_at(&socket, "status"), None);
        let _ = std::fs::remove_dir_all(socket.parent().unwrap());
    }

    #[test]
    fn a_proxy_that_is_not_there_gives_no_answer_not_an_empty_one() {
        let nowhere = std::env::temp_dir().join(format!("yantrik-left-today-nowhere-{}/control", std::process::id()));
        assert_eq!(egress_at(&nowhere, "status"), None);
        assert_eq!(connections_at(&nowhere, "2026-12-06"), None);
    }
}
