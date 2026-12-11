//! History rows: the commands that begin with what is typed, best first.
//!
//! One command is one row however often it ran. Ranked by, in this order: it ran in this folder
//! (its latest run did), its latest run worked (a failed one sits below one that worked), then how
//! recently and how often.

use std::collections::HashMap;
use std::path::Path;

use crate::history::Entry;

pub struct Ranked {
    pub command: String,
}

struct Seen {
    last: usize,
    count: usize,
    here: bool,
    worked: bool,
}

/// Commands that start with `typed` and are longer than it, best first, at most a few more than
/// the list shows (the list de-duplicates against other rows).
pub fn rank(typed: &str, history: &[Entry], dir: &Path) -> Vec<Ranked> {
    let here = dir.display().to_string();
    let mut seen: HashMap<&str, Seen> = HashMap::new();
    for (at, e) in history.iter().enumerate() {
        // Only a command that is known to have worked is offered: what failed is where a mistyped
        // password lives, and a seeded line (no status) has not been seen to end.
        if e.status == Some(0) && e.command.len() > typed.len() && e.command.starts_with(typed) {
            let s = seen.entry(&e.command).or_insert(Seen { last: at, count: 0, here: false, worked: true });
            s.count += 1;
            s.last = at;
            s.here = !e.dir.is_empty() && e.dir == here;
            s.worked = e.status.map_or(true, |n| n == 0);
        }
    }
    let total = history.len().max(1) as f64;
    let score = |s: &Seen| s.last as f64 / total + 0.5 * (1.0 + s.count as f64).ln() / 51f64.ln();
    let mut all: Vec<(&str, Seen)> = seen.into_iter().collect();
    all.sort_by(|(an, a), (bn, b)| {
        (b.here, b.worked)
            .cmp(&(a.here, a.worked))
            .then(score(b).total_cmp(&score(a)))
            .then(an.cmp(bn))
    });
    all.into_iter().take(super::ROWS + 2).map(|(c, _)| Ranked { command: c.to_string() }).collect()
}
