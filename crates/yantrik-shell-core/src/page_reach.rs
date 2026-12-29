//! What a web page a mind made may name, before it is opened in the person's browser (#2153).

use std::path::Path;

/// A page is read up to this much, as text; a larger one is not opened, so nothing hides past the end of the read.
pub const MAX_PAGE_BYTES: u64 = 2 * 1024 * 1024;

/// The types the browser runs or loads from: a page of these can send what is written in it.
pub const PAGE_TYPES: &[&str] = &[".html", ".htm", ".xhtml", ".svg", ".xml"];

/// The one line the card says of such a page (#2153).
pub const PAGE_CARD_LINE: &str = "Opens in your browser. A web page can load things from the internet and send what is written in it.";

/// Whether a file of this name is a page for the browser.
pub fn is_page(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    PAGE_TYPES.iter().any(|t| lower.ends_with(t))
}

/// Attributes whose value is an address the browser loads.
const ADDRESS_ATTRIBUTES: &[&str] = &["src", "href", "data", "srcdoc", "action", "poster"];

fn part_of_a_name(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// The value that starts at `rest`: quoted, or bare up to a space or `>`.
fn value_at(rest: &str) -> &str {
    let rest = rest.trim_start();
    match rest.chars().next() {
        Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or_default(),
        _ => rest.split(|c: char| c.is_whitespace() || c == '>' || c == ')').next().unwrap_or_default(),
    }
}

/// Whether an address reaches the person's own files: it begins with `/` or `~`.
fn is_local(address: &str) -> bool {
    address.trim().starts_with(['/', '~'])
}

/// Every address `text` gives to an attribute of [`ADDRESS_ATTRIBUTES`], to `url(` or to `@import`, with where it was.
fn addresses(text: &str) -> Vec<(&'static str, String)> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for name in ADDRESS_ATTRIBUTES {
        for (at, _) in lower.match_indices(name) {
            if lower[..at].chars().next_back().is_some_and(part_of_a_name) {
                continue;
            }
            let after = lower[at + name.len()..].trim_start();
            if let Some(rest) = after.strip_prefix('=') {
                let offset = text.len() - rest.len();
                found.push((*name, value_at(&text[offset..]).to_string()));
            }
        }
    }
    for (at, _) in lower.match_indices("url(") {
        found.push(("url(", value_at(&text[at + 4..]).to_string()));
    }
    for (at, _) in lower.match_indices("@import") {
        let rest = text[at + 7..].trim_start();
        if !rest.to_lowercase().starts_with("url(") {
            found.push(("@import", value_at(rest).to_string()));
        }
    }
    found
}

/// The sentence a page is refused with if it names a file of the person's, or `None` when it names none.
///
/// What it cannot see: script can build such an address from pieces. This is a check of what the page
/// says, not a wall; the page runs in the person's browser as a local file.
pub fn refusal(text: &str) -> Option<String> {
    if text.to_lowercase().contains("file:") {
        return Some("This page names a `file:` address, which would show the person's own files, so nothing was opened. Use a plain relative address beside the page, or an https: one, and try again.".into());
    }
    let (place, address) = addresses(text).into_iter().find(|(_, a)| is_local(a))?;
    let shown: String = address.trim().chars().take(80).collect();
    Some(format!(
        "This page names the path `{shown}` in `{place}`, which would show the person's own files, so nothing was opened. Use a plain relative address beside the page, or an https: one, and try again."
    ))
}

/// [`refusal`] for the file at `full`, read up to [`MAX_PAGE_BYTES`].
pub fn check_file(name: &str, full: &Path) -> Result<(), String> {
    use std::io::Read;
    let unread = |why: &str| format!("{name} could not be checked ({why}), so nothing was opened.");
    let file = std::fs::File::open(full).map_err(|e| unread(&e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(MAX_PAGE_BYTES + 1).read_to_end(&mut bytes).map_err(|e| unread(&e.to_string()))?;
    if bytes.len() as u64 > MAX_PAGE_BYTES {
        return Err(format!("{name} is too large to check for what it names (over 2 MB), so nothing was opened."));
    }
    match refusal(&String::from_utf8_lossy(&bytes)) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "page_reach_tests.rs"]
mod tests;
