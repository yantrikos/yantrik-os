//! Which tier an address is, and what a tier's answer about its day says of how tight it is (#2066).
//! An account somebody typed in has no tier on it, but its address may be a tier's: its headers are
//! then read as the tier's are.

use super::{FreeTier, FREE_TIERS, TIGHT_PER_DAY};

/// The host and path of an `https` address with nothing else in it: no sign-in details, query,
/// fragment, backslash, space or port but the usual one. Anything else is no address to compare.
fn plain(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") || rest.contains(|c: char| matches!(c, '@' | '?' | '#' | '\\') || c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    if host.is_empty() || host.contains(':') {
        return None;
    }
    Some((host.to_ascii_lowercase(), path.trim_end_matches('/').to_string()))
}

/// The tier whose address `base_url` is, compared as a parsed address (scheme, host, port and
/// path), never as a piece of text: `https://api.groq.com.example.org/openai/v1` is not Groq's.
pub fn tier_at(base_url: &str) -> Option<&'static FreeTier> {
    let given = plain(base_url)?;
    FREE_TIERS.iter().find(|t| plain(t.base_url).as_ref() == Some(&given))
}

/// Whether an account that says it takes `per_day` requests a day is tight: the one meaning
/// ([`TIGHT_PER_DAY`], the same edge as [`FreeTier::tight_limit`]).
pub fn tight_day(per_day: u64) -> bool {
    per_day <= TIGHT_PER_DAY
}
