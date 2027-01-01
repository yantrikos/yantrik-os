//! The plain question for showing a file and for the mind's own browser (#2166).
//!
//! Only when every argument is understood and shown whole; else `None`, and the card is what it was.
//! Names and paths are the call's own arguments as the card binds them, drawn through `visible`;
//! nothing here reads a word of the caller's about its call. The full destination stands on its own line.
//! Only a short normalized web address with a restricted alphabet can also appear in a question.
use crate::approval_wording::{is_quote, visible};
use yantrik_app_runtime::place::shown_host;
use yantrik_shell_core::show_file::{is_page, PAGE_CARD_LINE};

/// The question, and the facts that stand under it, one line each. The asker is put in front by the caller.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plain {
    pub title: String,
    pub facts: String,
}

/// The longest name drawn inside a question; a longer one is cut in the middle, and stands whole in the facts.
const NAME_CHARS: usize = 40;

/// `visible`, with every quotation mark escaped so a name cannot close the quotes the question puts round it.
pub(super) fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in visible(text).chars() {
        if is_quote(c) {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` as `quoted` draws it, cut in the middle so that what is drawn is at most `max` characters, the cut marked with an ellipsis.
/// The cut is made after the escapes are put in, and never inside one: a name of quotation marks is not 200 characters on the line.
pub(super) fn quoted_cut(text: &str, max: usize) -> String {
    let drawn: Vec<String> = text.chars().map(|c| quoted(&c.to_string())).collect();
    let width = |tokens: &[String]| tokens.iter().map(|t| t.chars().count()).sum::<usize>();
    if width(&drawn) <= max {
        return drawn.concat();
    }
    let keep = max.saturating_sub(1);
    let (head_room, tail_room) = (keep - keep / 2, keep / 2);
    let mut head: Vec<&str> = Vec::new();
    let mut used = 0;
    for token in &drawn {
        if used + token.chars().count() > head_room {
            break;
        }
        used += token.chars().count();
        head.push(token);
    }
    let mut tail: Vec<&str> = Vec::new();
    used = 0;
    for token in drawn.iter().rev() {
        if used + token.chars().count() > tail_room {
            break;
        }
        used += token.chars().count();
        tail.push(token);
    }
    tail.reverse();
    format!("{}…{}", head.concat(), tail.concat())
}

/// `text` cut in the middle to at most `max` characters, the cut marked with an ellipsis.
pub(super) fn cut_middle(text: &str, max: usize) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let (head, tail) = (keep - keep / 2, keep / 2);
    format!("{}…{}", all[..head].iter().collect::<String>(), all[all.len() - tail..].iter().collect::<String>())
}

/// The value of an argument row `name: value`, when it is there whole: not empty, not cut by the card's bound.
pub(super) fn whole_value<'a>(row: &'a str, name: &str) -> Option<&'a str> {
    let value = row.strip_prefix(name)?.strip_prefix(": ")?;
    let cut = value.ends_with(" characters in full)") && value.contains('…');
    (!value.trim().is_empty() && !cut).then_some(value)
}

/// A whole path of the person's: `~/…` or `/…`, no newline, nothing after the last slash missing.
fn path_of(value: &str) -> Option<&str> {
    let named = value.rsplit('/').next().filter(|name| !name.is_empty() && *name != "." && *name != "..")?;
    ((value.starts_with("~/") || value.starts_with('/')) && value.trim() == value && !named.trim().is_empty()).then_some(value)
}

fn name_in(path: &str) -> String {
    quoted_cut(path.rsplit('/').next().unwrap_or(path), NAME_CHARS)
}

/// Only accept a whole destination. A bare name depends on the Files cursor.
pub(super) fn open_file(rows: &[String], in_browser: &dyn Fn(&str) -> bool) -> Option<Plain> {
    let joined;
    let path = match rows {
        [row] => path_of(whole_value(row, "path").or_else(|| whole_value(row, "name"))?)?,
        [a, b] => {
            let name = whole_value(a, "name").or_else(|| whole_value(b, "name"))?;
            let parent = whole_value(a, "parent").or_else(|| whole_value(b, "parent"))?;
            if name.contains('/') || name.trim() != name || parent.trim() != parent {
                return None;
            }
            joined = format!("{}/{name}", parent.trim_end_matches('/'));
            path_of(&joined)?
        }
        _ => return None,
    };
    let file = path.rsplit('/').next().unwrap_or(path);
    let name = name_in(path);
    let shown = visible(path);
    // A page is named a page, and a browser is named, only where the browser is what opens it: `show_file::is_page` is the one list,
    // and the person's own app for it is the one that opens it.
    Some(if is_page(file) && in_browser(file) {
        Plain { title: format!("Open “{name}” in your browser?"), facts: format!("{shown}\n{PAGE_CARD_LINE}") }
    } else {
        Plain { title: format!("Open “{name}”?"), facts: shown }
    })
}

/// Keep the exact destination below the question even when a short address fits in it.
pub(super) fn show_page(rows: &[String]) -> Option<Plain> {
    let [row] = rows else { return None };
    let url = whole_value(row, "url")?;
    let address = crate::open_url::normalized(url).ok()?;
    let short = address.strip_prefix("https://").unwrap_or(&address);
    let title = if short.len() <= 72 && short.chars().all(|c| c.is_ascii_alphanumeric() || ".:/_-".contains(c)) {
        format!("Open {short} in your browser?")
    } else {
        "Open this page in your browser?".into()
    };
    Some(Plain { title, facts: visible(url) })
}

/// `browser.go` with one argument, `url` (and `new_tab: false`, which says nothing more).
pub(super) fn browse(rows: &[String]) -> Option<Plain> {
    let mut url = None;
    for row in rows {
        if let Some(v) = whole_value(row, "url") {
            if url.replace(v).is_some() {
                return None;
            }
        } else if row != "new_tab: false" {
            return None;
        }
    }
    let url = url?;
    if let Some(path) = path_of(url) {
        return Some(Plain { title: format!("Let it look at “{}” in its own browser?", name_in(path)), facts: visible(path) });
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    // Sign-in details in front of the host are what makes one address pass for another: the card it had.
    if rest.is_empty() || authority.contains('@') || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    // The host as every surface draws it, and only a host that is plain: letters, digits, dots, dashes, a port, brackets for an address.
    let host = shown_host(url);
    let plain = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    plain.then(|| Plain { title: format!("Let it open a page of {host} in its own browser?"), facts: visible(url) })
}

#[cfg(test)]
#[path = "plain_ask_tests.rs"]
mod tests;
