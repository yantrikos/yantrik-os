//! Who vouches for a message: the `Authentication-Results` rule of design 4.1.
//!
//! Only a provider profile (`profiles.rs`) can vouch. The top-most `Authentication-Results` header
//! counts, and only when it sits above the first `Received` header, that header's `by` host is the
//! result's server id, the host fits the profile, and the arrival times agree. A lower header is
//! never looked at for a better answer. Missing, malformed or inconsistent is `Unknown`.

use super::profiles::Profile;
use super::source::Header;

/// The arrival time and the receiving line may differ by this many seconds.
pub const ARRIVAL_SLACK: i64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Pass,
    Fail,
    Unknown,
}

impl Auth {
    pub fn as_str(self) -> &'static str {
        match self {
            Auth::Pass => "pass",
            Auth::Fail => "fail",
            Auth::Unknown => "unknown",
        }
    }
}

/// Drop `(comments)` and the inside of `"quoted strings"`, so a `;` or `dmarc=pass` hidden in
/// either cannot be read as a result.
pub(super) fn strip_quoted(text: &str) -> String {
    let (mut out, mut depth, mut quoted, mut escaped) = (String::new(), 0usize, false, false);
    for c in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if depth > 0 || quoted => escaped = true,
            '"' if depth == 0 => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => depth -= 1,
            _ if depth > 0 || quoted => {}
            _ => out.push(c),
        }
    }
    out
}

/// The verdict for one message under the account's profile. `from` is the one From address.
/// No profile, no voucher.
pub fn authenticated(h: &Header, profile: Option<&Profile>) -> Auth {
    let Some(profile) = profile else { return Auth::Unknown };
    let Some(top) = h.auth_results.first() else { return Auth::Unknown };
    if !h.auth_above_received {
        return Auth::Unknown;
    }
    let clean = strip_quoted(top);
    let mut parts = clean.split(';');
    let id = parts.next().unwrap_or("").split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let id = super::profiles::without_one_dot(&id).to_string();
    let Some(by) = h.received_by.as_deref().map(|b| super::profiles::without_one_dot(b).to_ascii_lowercase()) else { return Auth::Unknown };
    if id.is_empty() || id != by || !h.received_by.as_deref().is_some_and(|raw| profile.matches_server(raw)) {
        return Auth::Unknown;
    }
    match (h.received_at, h.internal_date) {
        (Some(r), i) if r > 0 && i > 0 && (r - i).abs() <= ARRIVAL_SLACK => {}
        _ => return Auth::Unknown,
    }
    let from = h.single_sender().then_some(h.from.as_str());
    structural(parts, from)
}

/// The results of one field, read structurally (comments and quotes already removed).
fn structural<'a>(parts: impl Iterator<Item = &'a str>, from: Option<&str>) -> Auth {
    let from_domain = from.and_then(|f| f.rsplit_once('@')).map(|(_, d)| d.trim_end_matches('.').to_ascii_lowercase());
    let mut seen = Vec::new();
    for part in parts {
        let mut tokens = part.split_whitespace();
        let first = tokens.next().unwrap_or("");
        if let Some((method, result)) = first.split_once('=') {
            if method.eq_ignore_ascii_case("dmarc") {
                let mut result = result.to_ascii_lowercase();
                if result == "pass" {
                    let header_from = tokens
                        .find_map(|t| t.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case("header.from")).map(|(_, v)| v))
                        .map(|v| v.trim_end_matches('.').to_ascii_lowercase());
                    if header_from.is_none() || header_from != from_domain {
                        result = "unclear".into();
                    }
                }
                seen.push(result);
            }
        }
    }
    if seen.is_empty() {
        Auth::Unknown
    } else if seen.iter().all(|r| r == "pass") {
        Auth::Pass
    } else if seen.iter().all(|r| r == "fail") {
        Auth::Fail
    } else {
        Auth::Unknown
    }
}
