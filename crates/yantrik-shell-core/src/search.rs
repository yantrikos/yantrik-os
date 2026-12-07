//! The one scorer for "which app did they mean?".
//!
//! The launcher's grid, its Running list and the Lens all ask it. A typed name ranks by how much
//! of the app's own name it is: the exact name first, then a name that starts with it, then a
//! word of the name, then the id, and only then the places an app merely mentions the word
//! (its categories, its description). So "settings" opens Settings, not whatever describes itself
//! as having settings.

use crate::apps::DesktopEntry;

/// How many the Lens offers. The launcher shows every match.
const LENS_LIMIT: usize = 6;

/// How well `query` finds something with these fields: `None` when it does not, `Some(0)` for an
/// empty query (everything matches, nothing outranks anything), otherwise a score where more is
/// better. Every word of the query has to be found in some field, case-insensitively.
///
/// Callers without a .desktop entry (a running window) pass what they have and `""` for the rest.
pub fn score_fields(query: &str, name: &str, id: &str, exec: &str, categories: &str, comment: &str) -> Option<u32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let (name, id, categories, comment) =
        (name.to_lowercase(), id.to_lowercase(), categories.to_lowercase(), comment.to_lowercase());
    let exec = exec.to_lowercase();
    let exec = exec.rsplit('/').next().unwrap_or("");
    let bare_id = id.strip_prefix("yantrik-").unwrap_or(&id);

    let everywhere = [name.as_str(), id.as_str(), exec, categories.as_str(), comment.as_str()];
    if !q.split_whitespace().all(|w| everywhere.iter().any(|f| f.contains(w))) {
        return None;
    }
    let tier = if name == q {
        100
    } else if name.starts_with(&q) {
        90
    } else if starts_a_word(&name, &q) {
        80
    } else if bare_id == q || id == q {
        70
    } else if id.contains(&q) {
        60
    } else if name.contains(&q) {
        50
    } else if exec.contains(&q) {
        40
    } else if categories.contains(&q) {
        20
    } else if comment.contains(&q) {
        10
    } else {
        // Every word is somewhere, no one field holds them together.
        5
    };
    Some(tier)
}

/// Whether `q` begins a word of `name` ("monitor" in "system monitor").
fn starts_a_word(name: &str, q: &str) -> bool {
    name.match_indices(q).any(|(i, _)| name[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
}

/// `entry`'s score for `query`, from [`score_fields`].
pub fn score(query: &str, e: &DesktopEntry) -> Option<u32> {
    score_fields(query, &e.name, &e.app_id, &e.exec, &e.categories, &e.comment)
}

/// Every entry that matches, best first. Equal scores keep the order they came in, so an empty
/// query gives the catalogue as it is.
pub fn ranked<'a>(query: &str, entries: impl IntoIterator<Item = &'a DesktopEntry>) -> Vec<&'a DesktopEntry> {
    let mut scored: Vec<(&DesktopEntry, u32)> =
        entries.into_iter().filter_map(|e| Some((e, score(query, e)?))).collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1));
    scored.into_iter().map(|(e, _)| e).collect()
}

/// The best few, for the Lens.
pub fn search<'a>(query: &str, entries: &'a [DesktopEntry]) -> Vec<&'a DesktopEntry> {
    let mut found = ranked(query, entries);
    found.truncate(LENS_LIMIT);
    found
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
