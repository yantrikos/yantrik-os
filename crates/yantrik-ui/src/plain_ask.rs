//! The plain question for showing a file and for the mind's own browser (#2166).
//!
//! Only when every argument is understood and shown whole; else `None`, and the card is what it was.
//! Names and paths are the call's own arguments as the card binds them, drawn through `visible`;
//! nothing here reads a word of the caller's about its call.
use crate::approval_wording::{is_quote, visible};

/// The question, and the facts that stand under it. The asker is put in front by the caller.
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
    quoted(&cut_middle(path.rsplit('/').next().unwrap_or(path), NAME_CHARS))
}

fn is_page(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    ["html", "htm", "xhtml"].iter().any(|ext| name.rsplit_once('.').is_some_and(|(stem, e)| !stem.is_empty() && e == *ext))
}

/// `shell.files_open` with one argument, `path`.
pub(super) fn open_file(rows: &[String]) -> Option<Plain> {
    let [row] = rows else { return None };
    let path = path_of(whole_value(row, "path")?)?;
    let name = name_in(path);
    let shown = visible(path);
    Some(if is_page(path) {
        Plain {
            title: format!("Open “{name}” in your browser?"),
            facts: format!("The page is {shown}. A web page can load things and send what is written in it."),
        }
    } else {
        Plain { title: format!("Open “{name}”?"), facts: format!("The file is {shown}.") }
    })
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
        return Some(Plain {
            title: format!("Let it look at “{}” in its own browser?", name_in(path)),
            facts: format!("The file is {}.", visible(path)),
        });
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    let address = rest.is_some_and(|rest| !rest.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    address.then(|| Plain { title: "Let it open this page in its own browser?".into(), facts: visible(url) })
}

#[cfg(test)]
#[path = "plain_ask_tests.rs"]
mod tests;
