//! A mind's answer when this machine has no network (#1931, the cable out on VM 541): one plain sentence, decided by
//! pure functions here and put in by the gateway's `WhenOffline`, so the shell and the tests use the same rule.
//!
//! The sentence is said only when the machine is known to be offline (what the bar shows as "Offline"; no reading
//! yet is not offline) and the model asked is neither on this machine nor on the home network. It never names the
//! gateway's address, or any address.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicU8, Ordering};

/// What a person reads.
pub const SAYS: &str = "You're offline, and this model needs the internet. It will work again when the network is back.";

/// Added, when the desktop does plain commands with no mind.
pub const PLAIN_COMMANDS: &str = "Plain commands like \"volume 30\" still work.";

/// The code the harness reads beside the words.
pub const CODE: &str = "offline";

const UNKNOWN: u8 = 0;
const ONLINE: u8 = 1;
const OFFLINE: u8 = 2;

/// What the shell last read of the network. Written by the shell, read by the gateway's thread.
static SEEN: AtomicU8 = AtomicU8::new(UNKNOWN);

/// The shell has read the network: `online` is what the bar shows.
pub fn set_online(online: bool) {
    SEEN.store(if online { ONLINE } else { OFFLINE }, Ordering::Relaxed);
}

/// Whether the shell has read the network and found it down. Before any reading: no.
pub fn is_offline() -> bool {
    SEEN.load(Ordering::Relaxed) == OFFLINE
}

/// The host of an address as written (`http://user@host:7460/v1`, `[::1]:80`): lower case, no port.
fn host_of(base_url: &str) -> String {
    let rest = base_url.trim().split_once("://").map_or(base_url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or_default()
    } else {
        authority.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(authority, |(h, _)| h)
    };
    host.trim_end_matches('.').to_lowercase()
}

fn home_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || (o[0] == 100 && (64..128).contains(&o[1]))
}

fn home_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || ip.to_ipv4_mapped().is_some_and(home_v4)
}

/// Whether the model at this address is on this machine or on the home network: a loopback or private address, or a
/// name that is only ever a local one (`localhost`, a single word, `.local`, `.lan`, `.home`, `.internal`).
/// What cannot be told is not "home": it is asked for online.
pub fn is_here_or_home(base_url: &str) -> bool {
    let host = host_of(base_url);
    if host.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => home_v4(v4),
            IpAddr::V6(v6) => home_v6(v6),
        };
    }
    !host.contains('.') || ["local", "lan", "home", "internal", "localdomain"].iter().any(|s| host.ends_with(&format!(".{s}")))
}

/// The sentence for a call to `base_url` that could not be made, or `None` when the machine is not known to be
/// offline or the model is here or at home (then the failure is about something else, and is said as it was).
pub fn sentence(offline: bool, base_url: &str, plain_commands: bool) -> Option<String> {
    if !offline || is_here_or_home(base_url) {
        return None;
    }
    Some(if plain_commands { format!("{SAYS} {PLAIN_COMMANDS}") } else { SAYS.to_string() })
}

/// What the composer's line says: `said` is "Answered online by ..." (from the exact `destination`), and while the
/// machine is offline a model that is not here or at home is "Offline". Any other line is as it was.
pub fn composer_line(destination: &str, said: &str, offline: bool) -> String {
    if !offline || !said.starts_with("Answered online by ") {
        return said.to_string();
    }
    let at_home = destination
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| matches!(c, ',' | '(' | ')' | ';' | '\u{b7}')))
        .any(|t| (t.contains('.') || t == "localhost") && is_here_or_home(t));
    if at_home { said.to_string() } else { "Offline".to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn here_and_home_are_told_from_the_internet() {
        for here in [
            "http://127.0.0.1:11434/v1", "http://localhost:11434/v1", "http://[::1]:8080/v1", "http://192.168.1.20:11434/v1", "http://10.0.0.5/v1",
            "http://172.20.1.1:8000", "http://169.254.3.4", "http://100.101.102.103:8080", "http://nas:11434/v1", "http://studio.local:11434/v1",
            "http://box.lan/v1", "http://u:p@192.168.0.2:1/x", "http://[fd12::1]/v1", "http://[fe80::1]/v1", "https://Pi.Home./v1",
        ] {
            assert!(is_here_or_home(here), "{here}");
        }
        for far in [
            "https://api.groq.com/openai/v1", "https://api.openai.com/v1", "http://8.8.8.8/v1", "http://172.32.0.1/v1", "http://100.128.0.1/v1",
            "http://192.168.1.20.example.com/v1", "https://openrouter.ai/api/v1", "", "http://", "http://[2001:db8::1]/v1",
        ] {
            assert!(!is_here_or_home(far), "{far}");
        }
    }

    #[test]
    fn the_sentence_is_said_for_a_model_on_the_internet_with_the_network_out_and_not_otherwise() {
        let far = "https://api.groq.com/openai/v1";
        assert_eq!(sentence(true, far, false).as_deref(), Some("You're offline, and this model needs the internet. It will work again when the network is back."));
        assert_eq!(
            sentence(true, far, true).as_deref(),
            Some("You're offline, and this model needs the internet. It will work again when the network is back. Plain commands like \"volume 30\" still work.")
        );
        assert_eq!(sentence(false, far, true), None, "online, or not yet read: the failure is about something else");
        assert_eq!(sentence(true, "http://127.0.0.1:11434/v1", true), None, "a model on this machine does not need the network");
        assert_eq!(sentence(true, "http://192.168.1.20:11434/v1", true), None, "nor one at home");
    }

    #[test]
    fn what_a_person_reads_has_no_address_and_no_code() {
        for said in [SAYS.to_string(), format!("{SAYS} {PLAIN_COMMANDS}")] {
            assert!(!said.contains("127.") && !said.contains("7460") && !said.contains("502") && !said.contains('`') && !said.contains("provider"), "{said}");
        }
    }

    #[test]
    fn the_composer_says_offline_for_an_online_model_while_the_network_is_out() {
        let sends = "Sends your message and conversation context to: Groq (free) \u{b7} openai/gpt-oss-20b, through this desktop's gateway";
        let online = "Answered online by Groq (free)";
        assert_eq!(composer_line(sends, online, true), "Offline");
        assert_eq!(composer_line(sends, online, false), online, "online, or not yet read");
        assert_eq!(composer_line("Stays on this machine", "Answered on this computer", true), "Answered on this computer");
        assert_eq!(composer_line("", "", true), "");
        let home = "Sends your message and conversation context to: Ollama at 192.168.1.20:11434";
        assert_eq!(composer_line(home, "Answered online by Ollama at 192.168.1.20:11434", true), "Answered online by Ollama at 192.168.1.20:11434");
        let here = "Sends your message and conversation context to: Ollama at 127.0.0.1:11434";
        assert_eq!(composer_line(here, "Answered online by Ollama at 127.0.0.1:11434", true), "Answered online by Ollama at 127.0.0.1:11434");
    }
}
