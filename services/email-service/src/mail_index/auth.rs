//! Who vouches for a message: the `Authentication-Results` rule of design 4.1.
//!
//! Only the header the account's own receiving server added counts, and that is the top-most one:
//! a receiving server puts its header above everything already in the message, so a copy lower
//! down was written by someone else. Missing or unclear is `Unknown`, never `Pass`.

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

/// The registrable domain of a host, without a public-suffix list: the last two labels, or three
/// when the second-last is a common second-level label under a two-letter country code
/// (`example.co.uk`). A host that is a bare name or an address is returned as it is.
pub fn registrable(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() <= 2 {
        return host;
    }
    let n = labels.len();
    let second_level = ["co", "com", "org", "net", "gov", "edu", "ac", "or", "ne", "go"];
    let take = if labels[n - 1].len() == 2 && second_level.contains(&labels[n - 2]) { 3 } else { 2 };
    labels[n - take..].join(".")
}

/// Drop `(comments)` and the inside of `"quoted strings"`, so a `;` or `dmarc=pass` hidden in
/// either cannot be read as a result.
fn strip_quoted(text: &str) -> String {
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

fn server_is_ours(id: &str, trusted: &[String], imap_host: &str, own_address: &str) -> bool {
    let id = id.trim_end_matches('.').to_ascii_lowercase();
    if id.is_empty() {
        return false;
    }
    if !trusted.is_empty() {
        return trusted.iter().any(|t| t.trim().trim_end_matches('.').eq_ignore_ascii_case(&id));
    }
    let own_domain = own_address.rsplit_once('@').map(|(_, d)| d).unwrap_or("");
    [imap_host, own_domain]
        .iter()
        .filter(|h| !h.trim().is_empty())
        .map(|h| registrable(h))
        .any(|dom| id == dom || id.ends_with(&format!(".{dom}")))
}

/// `results` are the values of every `Authentication-Results` header of the message, top first.
pub fn authenticated(results: &[String], trusted: &[String], imap_host: &str, own_address: &str) -> Auth {
    let Some(top) = results.first() else { return Auth::Unknown };
    let clean = strip_quoted(top);
    let mut parts = clean.split(';');
    let id = parts.next().unwrap_or("").split_whitespace().next().unwrap_or("");
    if !server_is_ours(id, trusted, imap_host, own_address) {
        return Auth::Unknown;
    }
    let mut seen = Vec::new();
    for part in parts {
        let first = part.split_whitespace().next().unwrap_or("");
        if let Some((method, result)) = first.split_once('=') {
            if method.eq_ignore_ascii_case("dmarc") {
                seen.push(result.to_ascii_lowercase());
            }
        }
    }
    if seen.is_empty() {
        Auth::Unknown
    } else if seen.iter().all(|r| r == "pass") {
        Auth::Pass
    } else if seen.iter().any(|r| r == "fail") {
        Auth::Fail
    } else {
        Auth::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrable_domains() {
        assert_eq!(registrable("imap.mail.example.org"), "example.org");
        assert_eq!(registrable("imap.example.co.uk"), "example.co.uk");
        assert_eq!(registrable("example.org"), "example.org");
    }

    #[test]
    fn a_hidden_result_in_a_comment_or_quote_is_not_read() {
        let h = vec!["mx.example.org; dmarc=fail (dmarc=pass) reason=\"; dmarc=pass\"".to_string()];
        assert_eq!(authenticated(&h, &[], "imap.example.org", "me@example.org"), Auth::Fail);
    }

    #[test]
    fn a_trusted_list_replaces_the_domain_rule() {
        let h = vec!["mx.google.com; dmarc=pass header.from=a.example".to_string()];
        assert_eq!(authenticated(&h, &[], "imap.gmail.com", "me@gmail.com"), Auth::Unknown);
        assert_eq!(authenticated(&h, &["mx.google.com".into()], "imap.gmail.com", "me@gmail.com"), Auth::Pass);
    }
}
