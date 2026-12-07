//! A note's line becomes a promise (Hold Y S4).
//!
//! For each unticked `- [ ]` item of a recently edited note: a plain-code first pass reads a verb of
//! giving and a name ("send, give, tell, email, bring, forward, share <Name> ..."), with an optional
//! "by 3pm" or "before the review". A model confirms it only when the caller has one set up (`confirm`);
//! with none, the first pass stands. What it finds is an agenda entry of kind `promise` from source
//! [`SOURCE`] (id: `<note id>#<line hash>#<occurrence>`), to a person matched by the one matcher
//! (`people`, S5), due at the clock time or at the start of the linked event, and `inferred` until the
//! person presses Right (S19; `inferred` is written once, when the promise is made, never again here).
//! A line that is not a promise, or is ticked, makes none. The entry's id is the note's id, a hash of the
//! line's words and an occurrence number for identical lines (never the item's place in the note), so
//! ticking or deleting an item above it changes nothing about it: a dropped promise stays dropped and a
//! confirmed one stays confirmed. An edited line closes its old promise and makes a new one, with its own
//! receipt; an entry whose line is gone is closed. Only the lines it keeps are stored.
//!
//! **Who sees one.** Not an agent reader of `describe shell` (a count; `describe::redact_for_agent`),
//! and not a mind: while a promise is `inferred` it is left out of `told`, the note every harness gets
//! each turn. It joins `told` only once confirmed, and then as "Promise to <first name>", with no line.
//!
//! The caller owns the clock and the sources, and writes the receipt for each [`Made`] (the shell does:
//! `receipts::made_own`).

use rusqlite::Connection;

use super::notes_dir::NoteLines;
use super::salience::{UrgencyFn, PERSON_CONFIDENCE};
use super::senses::{in_words, CalEvent, LINK_WINDOW_DAYS};
use super::store::{self, By, NewEntry};
use super::{Kind, NextStep, State};
use crate::people::{Match, People};

pub const SOURCE: &str = "note_promise";

const DAY: f64 = 86_400.0;
const TITLE_MAX: usize = 100;
/// Verbs of giving: "send Priya ...".
const VERBS: &[&str] = &["send", "give", "tell", "email", "bring", "forward", "share"];
/// Capitalised words that are not a name.
const NOT_NAMES: &[&str] = &["The", "This", "That", "These", "Those", "My", "Our", "Your", "His", "Her", "Their", "It", "Me", "Us", "Him", "Them", "A", "An", "All", "Everyone", "Everybody", "Anyone"];
/// Words skipped between "before" and the event's word.
const FILLER: &[&str] = &["the", "my", "our", "a", "an", "this", "that", "next"];

/// When a promise says it is due.
#[derive(Debug, Clone, PartialEq)]
pub enum When {
    Unsaid,
    /// "by 3pm", "by 15:30".
    Clock { hour: u32, min: u32 },
    /// "before the review": the words after "before".
    Before(Vec<String>),
}

/// What the first pass reads out of one line.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub verb: String,
    /// The first name as written.
    pub name: String,
    /// What is promised: the words between the name and the time.
    pub what: String,
    pub when: When,
}

/// A promise newly made this pass, for its receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    /// A stable id for the receipt's object, of bounded length whatever the note's path: a hash of the
    /// note's id and a hash of the line's words. It does not change when a line above moves it.
    pub object_id: String,
    pub label: String,
}

/// The first pass: `None` for a line that is not a promise to a named person.
pub fn parse(line: &str) -> Option<Parsed> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let verb = trim_word(words.first()?).to_lowercase();
    if !VERBS.contains(&verb.as_str()) {
        return None;
    }
    let name = trim_word(words.get(1)?);
    let mut chars = name.chars();
    let capital = chars.next().is_some_and(char::is_uppercase);
    if !capital || name.chars().count() < 2 || !name.chars().all(|c| c.is_alphabetic() || c == '-' || c == '\'') || name.ends_with("'s") || NOT_NAMES.contains(&name) {
        return None;
    }
    let rest = &words[2..];
    let cut = rest.iter().position(|w| matches!(trim_word(w).to_lowercase().as_str(), "by" | "before"));
    let (what, clause) = match cut {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, &rest[rest.len()..]),
    };
    let when = match clause.first().map(|w| trim_word(w).to_lowercase()) {
        Some(w) if w == "by" => clock(clause.get(1).copied()).map_or(When::Unsaid, |(hour, min)| When::Clock { hour, min }),
        Some(_) => {
            let ws: Vec<String> = clause[1..].iter().map(|w| trim_word(w).to_lowercase()).filter(|w| !w.is_empty() && !FILLER.contains(&w.as_str())).collect();
            if ws.is_empty() { When::Unsaid } else { When::Before(ws) }
        }
        None => When::Unsaid,
    };
    let what = what.join(" ");
    let what = what.trim_end_matches(|c: char| c.is_ascii_punctuation()).trim().to_string();
    Some(Parsed { verb, name: name.to_string(), what, when })
}

fn trim_word(w: &str) -> &str {
    w.trim_matches(|c: char| !c.is_alphanumeric())
}

/// "3pm", "3:30pm", "15:00" as (hour, minute).
fn clock(word: Option<&str>) -> Option<(u32, u32)> {
    let w = trim_word(word?).to_lowercase();
    let (digits, pm) = match (w.strip_suffix("pm"), w.strip_suffix("am")) {
        (Some(d), _) => (d, Some(true)),
        (_, Some(d)) => (d, Some(false)),
        _ => (w.as_str(), None),
    };
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None if pm.is_some() => (digits.parse::<u32>().ok()?, 0),
        None => return None, // a bare "by 3" is not a time
    };
    let h = match pm {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(true) => h % 12 + 12,
        Some(false) => h % 12,
        None => h,
    };
    (h < 24 && m < 60).then_some((h, m))
}

/// The nearest event in the next three days whose title has one of `words`.
fn event_for<'a>(words: &[String], events: &'a [CalEvent], now: f64) -> Option<&'a CalEvent> {
    events
        .iter()
        .filter(|e| e.start >= now && e.start <= now + LINK_WINDOW_DAYS * DAY)
        .filter(|e| {
            let title = e.title.to_lowercase();
            title.split(|c: char| !c.is_alphanumeric()).any(|t| words.iter().any(|w| w == t))
        })
        .min_by(|a, b| a.start.total_cmp(&b.start))
}

fn clip(s: &str) -> String {
    let t: String = s.trim().chars().take(TITLE_MAX).collect();
    if t.is_empty() { "(untitled)".into() } else { t }
}

fn fnv(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// One pass over the notes. `day_start` is local midnight today (unix seconds), which a clock time
/// is read against. `confirm` is a model's yes or no on a line, when one is set up; the first pass
/// stands without it. Returns the promises newly made, for their receipts.
pub fn gather_promises(
    conn: &Connection,
    now: f64,
    day_start: f64,
    notes: &[NoteLines],
    events: &[CalEvent],
    people: &People,
    confirm: Option<&dyn Fn(&str) -> bool>,
) -> rusqlite::Result<Vec<Made>> {
    store::migrate(conn)?;
    let tx = conn.unchecked_transaction()?;
    let mut made = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for note in notes {
        let mut occurrences: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for line in &note.items {
            let Some(p) = parse(line) else { continue };
            if confirm.is_some_and(|ok| !ok(line)) {
                continue;
            }
            let hash = fnv(line);
            let n = occurrences.entry(hash.clone()).and_modify(|n| *n += 1).or_insert(1);
            let source_id = format!("{}#{hash}#{n}", note.info.id);
            let (person, person_id, state) = match people.first_name(&p.name, now) {
                Match::One(who) => (who.name().to_string(), Some(who.id.clone()), "matched"),
                Match::Many(_) => (p.name.clone(), None, "ambiguous"),
                Match::Nobody => (p.name.clone(), None, "unknown"),
            };
            let linked = match &p.when {
                When::Before(words) => event_for(words, events, now),
                _ => None,
            };
            let due = match (&p.when, linked) {
                (_, Some(e)) => Some(e.start),
                (When::Clock { hour, min }, _) => Some(day_start + f64::from(*hour) * 3600.0 + f64::from(*min) * 60.0),
                _ => None,
            };
            let when_said = match (&p.when, linked) {
                (_, Some(e)) => format!(" Due when \u{201c}{}\u{201d} starts in {}.", clip(&e.title), in_words(e.start - now)),
                (When::Before(_), None) => " It says \u{201c}before\u{201d} something no event in the next three days matches, so it has no time.".into(),
                (When::Clock { .. }, _) => " Due at the time the line gives.".into(),
                _ => String::new(),
            };
            let who_said = match state {
                "matched" => format!("To {person}."),
                "ambiguous" => format!("To {person}: more than one {} is known, so it asks who and drafts nothing.", p.name),
                _ => format!("To {person}: nobody by that name is known, so it asks who and drafts nothing."),
            };
            let entry = NewEntry {
                source: SOURCE,
                source_id: source_id.clone(),
                kind: Kind::Promise,
                title: clip(line),
                title_public: true,
                state: State::Open,
                next_step: NextStep::Person,
                urgency: due.map_or(UrgencyFn::Constant { value: 0.3 }, UrgencyFn::dated),
                due_at: due,
                confidence: PERSON_CONFIDENCE.min(0.7),
                hold_until: 0.0,
                created_at: Some(note.info.edited),
            };
            // Made before at all (even if closed since): a promise the person dropped is not made again.
            let was = store::find(&tx, SOURCE, &source_id)?.is_some();
            store::upsert(&tx, &entry, now)?;
            let reason = format!("A line in the note \u{201c}{}\u{201d} reads as a promise, so it is marked inferred until you confirm it. {who_said}{when_said}", clip(&note.info.title));
            store::set_reason(&tx, SOURCE, &source_id, &reason)?;
            store::set_person(&tx, SOURCE, &source_id, &person, person_id.as_deref(), state)?;
            seen.insert(source_id.clone());
            if !was {
                store::mark_inferred(&tx, SOURCE, &source_id)?;
                made.push(Made { object_id: format!("{}-{}", &fnv(&note.info.id)[..16], fnv(line)), label: clip(line) });
            }
        }
    }
    let open: Vec<(String, i64)> = {
        let mut stmt = tx.prepare("SELECT source_id, id FROM agenda WHERE source = ?1 AND is_open = 1")?;
        let rows = stmt.query_map([SOURCE], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.flatten().collect()
    };
    for (sid, id) in open {
        if !seen.contains(&sid) {
            store::move_to(&tx, id, State::Dropped, By::Source, now)?;
        }
    }
    tx.commit()?;
    Ok(made)
}
