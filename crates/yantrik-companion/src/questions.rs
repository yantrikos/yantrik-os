//! Questions: asking how something went (#1761, Person 4).
//!
//! Plain code, no model. [`capture`] reads one of the person's own typed Lens messages and, if it
//! names a first-person, future, dated event of a safe kind, returns an [`Event`]. [`QuestionBook`]
//! keeps the open questions (locally, with the person's own words), decides when one may be asked
//! ([`QuestionBook::due`], which reuses [`crate::urge_gate`]), and records the outcome.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

use crate::urge_gate::{closed_reason, GateInputs};

/// Quiet seconds (no Lens turn, no job, no card waiting) before a question may be asked.
pub const QUIET_SECS: f64 = 600.0;
/// Seconds without any input before a question may be asked.
pub const NO_INPUT_SECS: f64 = 300.0;
/// How long after the event the question stays askable.
pub const ASK_WINDOW_DAYS: i64 = 3;
/// The card's own id prefix: whatever the person types next is never an answer to it.
pub const CARD_ID_PREFIX: &str = "question:";
/// Personal questions per local day.
pub const DAILY_LIMIT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Interview,
    Exam,
    Presentation,
    Trip,
    Move,
    Match,
    Performance,
    Deadline,
    Launch,
}

impl Kind {
    pub const ALL: &'static [Kind] = &[
        Kind::Interview, Kind::Exam, Kind::Presentation, Kind::Trip, Kind::Move,
        Kind::Match, Kind::Performance, Kind::Deadline, Kind::Launch,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Interview => "interview",
            Kind::Exam => "exam",
            Kind::Presentation => "presentation",
            Kind::Trip => "trip",
            Kind::Move => "move",
            Kind::Match => "match",
            Kind::Performance => "performance",
            Kind::Deadline => "deadline",
            Kind::Launch => "launch",
        }
    }

    /// What Settings → Notices shows for the kind.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Interview => "interviews",
            Kind::Exam => "exams",
            Kind::Presentation => "presentations",
            Kind::Trip => "trips",
            Kind::Move => "moves",
            Kind::Match => "matches and games",
            Kind::Performance => "performances",
            Kind::Deadline => "deadlines",
            Kind::Launch => "launches",
        }
    }

    pub fn question(self) -> &'static str {
        match self {
            Kind::Interview => "How did the interview go?",
            Kind::Exam => "How did the exam go?",
            Kind::Presentation => "How did the presentation go?",
            Kind::Trip => "How was the trip?",
            Kind::Move => "How did the move go?",
            Kind::Match => "How did the game go?",
            Kind::Performance => "How did the performance go?",
            Kind::Deadline => "Did you make the deadline?",
            Kind::Launch => "How did the launch go?",
        }
    }

    /// Two or three kind-specific answers.
    pub fn answers(self) -> &'static [&'static str] {
        match self {
            Kind::Trip => &["Great", "It was fine", "Rough"],
            Kind::Deadline => &["Made it", "Late", "Still working"],
            Kind::Match => &["We won", "We lost", "Didn't play"],
            Kind::Move => &["All done", "Still in progress"],
            _ => &["Went well", "Not great", "Still waiting"],
        }
    }
}

/// A captured event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub kind: Kind,
    pub date: NaiveDate,
    pub words: String,
}

const MAX_LEN: usize = 200;

/// Where a message came from. Only [`Source::PersonTyped`] is ever captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    PersonTyped,
    Mail,
    Web,
    Tool,
    Pasted,
    Mind,
}

const SENSITIVE: &[&str] = &[
    // health
    "doctor", "dr.", "dentist", "hospital", "surgery", "therapist", "therapy", "clinic", "checkup",
    "check-up", "diagnos", "medical", "medication", "prescription", "chemo", "scan", "biopsy",
    "pregnan", "sick", "ill ", "illness", "cancer", "psychiatr", "counsel",
    // law
    "court", "lawyer", "attorney", "trial", "hearing", "custody", "divorce",
    // money
    "pay ", "rent", "loan", "mortgage", "tax", "bill", "invoice", "salary", "debt", "bank",
    "credit", "$", "₹", "€", "£", "money", "payment",
    // mood, relationships, beliefs, identity
    "anxi", "depress", "panic", "breakup", "break up", "girlfriend", "boyfriend", "wedding",
    "date with", "church", "mosque", "temple", "prayer", "coming out", "funeral",
];

const HEDGES: &[&str] = &[
    "if ", " if ", "maybe", "might", "hope to", "hoping", "wish", "what if", "suppose", "imagine",
    "pretend", "story", "novel", "character", "in the movie", "said ", "says ", "told me", "wrote ",
    "?", "whether", "unless", "when i get", "would ", "could ", " had ", " was ", " went ", " did ", " were ", " yesterday",
];

const THIRD_PERSON: &[&str] = &[
    "my friend", "my sister", "my brother", "my mom", "my mother", "my dad", "my father",
    "my wife", "my husband", "my son", "my daughter", "my boss", "my colleague", "my coworker",
    "my cousin", "my teacher", "my neighbor", "my partner", " he ", " she ", " they ", " his ", " her ",
];

fn kind_of(t: &str) -> Option<Kind> {
    let has = |ws: &[&str]| ws.iter().any(|w| t.contains(w));
    if has(&["interview"]) { Some(Kind::Interview) }
    else if has(&[" exam", " exams", "my test", "final exam", "midterm"]) { Some(Kind::Exam) }
    else if has(&["presentation", "presenting", "give a talk", "my talk", "my pitch", "a pitch"]) { Some(Kind::Presentation) }
    else if has(&["flying to", "flight to", "trip to", "my trip", "driving to", "travelling to", "traveling to"]) { Some(Kind::Trip) }
    else if has(&["moving to", "moving house", "moving day", "i'm moving", "i am moving", "my move"]) { Some(Kind::Move) }
    else if has(&["my match", "my game", "tournament", "playing in", "football match", "cricket match"]) { Some(Kind::Match) }
    else if has(&["recital", "my concert", "my gig", "performing", "my performance", "my show"]) { Some(Kind::Performance) }
    else if has(&["deadline", "due on", "due friday", "due monday", "is due"]) { Some(Kind::Deadline) }
    else if has(&["launch", "launching", "go live", "going live", "ship on", "ship it on"]) { Some(Kind::Launch) }
    else { None }
}

fn weekday(w: &str) -> Option<Weekday> {
    Some(match w {
        "monday" | "mon" => Weekday::Mon,
        "tuesday" | "tue" | "tues" => Weekday::Tue,
        "wednesday" | "wed" => Weekday::Wed,
        "thursday" | "thu" | "thurs" => Weekday::Thu,
        "friday" | "fri" => Weekday::Fri,
        "saturday" | "sat" => Weekday::Sat,
        "sunday" | "sun" => Weekday::Sun,
        _ => return None,
    })
}

fn month(w: &str) -> Option<u32> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    if w.len() < 3 { return None; }
    M.iter().position(|m| w.starts_with(m)).map(|i| i as u32 + 1)
}

fn next_weekday(today: NaiveDate, wd: Weekday, in_next_week: bool) -> NaiveDate {
    let mut d = today + Duration::days(1);
    while d.weekday() != wd { d += Duration::days(1); }
    // "next Tuesday" is never in the current calendar week.
    while in_next_week && d.iso_week() == today.iso_week() { d += Duration::days(7); }
    d
}

fn ordinal(w: &str) -> Option<u32> {
    let digits: String = w.chars().take_while(|c| c.is_ascii_digit()).collect();
    let rest = &w[digits.len()..];
    if digits.is_empty() || !matches!(rest, "" | "st" | "nd" | "rd" | "th") { return None; }
    digits.parse().ok().filter(|d| (1..=31).contains(d))
}

/// The date the sentence names, strictly after `today`.
fn date_of(t: &str, today: NaiveDate) -> Option<NaiveDate> {
    let words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        if *w == "tomorrow" { return Some(today + Duration::days(1)); }
        if let Some(wd) = weekday(w) {
            let next = i > 0 && words[i - 1] == "next";
            return Some(next_weekday(today, wd, next));
        }
        // "the 20th", "20th", "on the 20"
        let prev = if i > 0 { words[i - 1] } else { "" };
        if let Some(day) = ordinal(w) {
            if let Some(m) = words.get(i + 1).and_then(|n| month(n)) {
                return resolve(today, m, day);
            }
            if let Some(m) = (i >= 2 && prev == "of").then(|| month(words[i - 2])).flatten() {
                return resolve(today, m, day);
            }
            if (prev == "the" || prev == "on") && (w.ends_with("th") || w.ends_with("st") || w.ends_with("nd") || w.ends_with("rd")) {
                // the next occurrence of that day of the month
                let mut d = today + Duration::days(1);
                for _ in 0..62 { if d.day() == day { return Some(d); } d += Duration::days(1); }
            }
        }
        if let Some(m) = month(w) {
            if let Some(day) = words.get(i + 1).and_then(|n| ordinal(n)) { return resolve(today, m, day); }
        }
    }
    None
}

fn resolve(today: NaiveDate, m: u32, d: u32) -> Option<NaiveDate> {
    let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
    if this > today { Some(this) } else { NaiveDate::from_ymd_opt(today.year() + 1, m, d) }
}

/// Reads one message. `None` unless it is the person's own typed, first-person, future, dated
/// event of a safe kind, stated plainly (not conditional, quoted, fictional or about someone else).
pub fn capture(text: &str, source: Source, today: NaiveDate) -> Option<Event> {
    if source != Source::PersonTyped { return None; }
    let raw = text.trim();
    if raw.is_empty() || raw.len() > MAX_LEN || raw.contains('\n') { return None; }
    // Quoted or pasted: any quote marks, code fences or a quote-reply marker.
    if raw.contains('"') || raw.contains('“') || raw.contains('`') || raw.starts_with('>') { return None; }
    let t = format!(" {} ", raw.to_lowercase());
    if SENSITIVE.iter().any(|w| t.contains(w)) { return None; }
    if HEDGES.iter().any(|w| t.contains(w)) { return None; }
    if THIRD_PERSON.iter().any(|w| t.contains(w)) { return None; }
    // First person: "I ..." / "I'm" / "my ..." / "we ..." as a plain statement.
    // "Flying to Denver on the 20th" drops the "I"; a participle that opens the message is first person.
    let elided = ["flying ", "moving ", "presenting ", "performing ", "launching ", "driving ", "traveling ", "travelling "]
        .iter().any(|w| t.starts_with(&format!(" {w}")));
    let first = elided || t.contains(" i ") || t.contains(" i'm ") || t.contains(" i've ") || t.contains(" my ") || t.contains(" we ") || t.contains(" i’m ");
    if !first { return None; }
    let kind = kind_of(&t)?;
    let date = date_of(&t, today)?;
    if date <= today || (date - today).num_days() > 60 { return None; }
    Some(Event { kind, date, words: raw.to_string() })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome { Open, Delivered, Answered, Skipped, Expired }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    pub id: u64,
    pub kind: Kind,
    /// The person's own words, verbatim. Local only.
    pub words: String,
    pub event_date: NaiveDate,
    pub outcome: Outcome,
    pub answer: Option<String>,
    pub delivered: bool,
}

impl Question {
    fn window(&self) -> (NaiveDate, NaiveDate) {
        (self.event_date + Duration::days(1), self.event_date + Duration::days(ASK_WINDOW_DAYS))
    }
    /// The card's own id (never a Lens turn's).
    pub fn card_id(&self) -> String { format!("{CARD_ID_PREFIX}{}", self.id) }
}

/// What the machine knows when asked whether to ask.
#[derive(Debug, Clone, Copy)]
pub struct Idle {
    pub gate: GateInputs,
    /// Seconds since the last Lens turn, running job or waiting card (whichever is latest).
    pub quiet_secs: f64,
    /// Seconds since any input.
    pub input_idle_secs: f64,
    /// The person's setting for the Questions family is Off.
    pub family_off: bool,
}

/// What the notice card carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub answers: Vec<String>,
    pub skip: &'static str,
    pub never: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Measures {
    pub delivered: u32,
    pub answered: u32,
    pub skipped: u32,
    pub expired: u32,
}

impl Measures {
    pub fn answer_rate(&self) -> Option<f64> {
        (self.delivered > 0).then(|| self.answered as f64 / self.delivered as f64)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct QuestionBook {
    pub questions: Vec<Question>,
    /// Kinds the person said never to ask about; shown, and undone, in Settings → Notices.
    pub never_kinds: Vec<Kind>,
    pub measures: Measures,
    pub dont_ask_counts: std::collections::BTreeMap<String, u32>,
    next_id: u64,
    /// (day, count) of questions delivered.
    asked_today: Option<(NaiveDate, u32)>,
    /// The id of the card currently showing.
    showing: Option<u64>,
}

impl QuestionBook {
    /// Capture a typed message; one question per event (same kind and date is not stored twice).
    pub fn note(&mut self, text: &str, source: Source, today: NaiveDate) -> Option<u64> {
        let ev = capture(text, source, today)?;
        if self.never_kinds.contains(&ev.kind) { return None; }
        if self.questions.iter().any(|q| q.kind == ev.kind && q.event_date == ev.date) { return None; }
        self.next_id += 1;
        self.questions.push(Question {
            id: self.next_id, kind: ev.kind, words: ev.words, event_date: ev.date,
            outcome: Outcome::Open, answer: None, delivered: false,
        });
        Some(self.next_id)
    }

    /// Mark every unanswered question whose window has passed as expired.
    pub fn expire(&mut self, today: NaiveDate) {
        for q in &mut self.questions {
            if matches!(q.outcome, Outcome::Open | Outcome::Delivered) && today > q.window().1 {
                if q.outcome == Outcome::Delivered && self.showing == Some(q.id) { self.showing = None; }
                q.outcome = Outcome::Expired;
                self.measures.expired += 1;
            }
        }
    }

    /// The card to post now, or `None`. Spends nothing until [`Self::deliver`] is called.
    pub fn due(&self, today: NaiveDate, idle: &Idle) -> Option<Card> {
        if idle.family_off || self.showing.is_some() { return None; }
        if closed_reason(&idle.gate).is_some() { return None; }
        if idle.quiet_secs < QUIET_SECS || idle.input_idle_secs < NO_INPUT_SECS { return None; }
        if let Some((d, n)) = self.asked_today { if d == today && n >= DAILY_LIMIT { return None; } }
        let q = self.questions.iter()
            .filter(|q| q.outcome == Outcome::Open && !self.never_kinds.contains(&q.kind))
            .filter(|q| { let (a, b) = q.window(); today >= a && today <= b })
            .min_by_key(|q| q.event_date)?;
        Some(Card {
            id: q.card_id(),
            title: q.kind.question().to_string(),
            answers: q.kind.answers().iter().map(|s| s.to_string()).collect(),
            skip: "Skip",
            never: format!("Don't ask about {}", q.kind.label()),
        })
    }

    /// The card was posted. Counts toward the day and the measures; never offered again.
    pub fn deliver(&mut self, card_id: &str, today: NaiveDate) {
        if let Some(q) = self.find_mut(card_id) {
            q.outcome = Outcome::Delivered;
            q.delivered = true;
            let id = q.id;
            self.showing = Some(id);
            self.measures.delivered += 1;
            self.asked_today = match self.asked_today {
                Some((d, n)) if d == today => Some((d, n + 1)),
                _ => Some((today, 1)),
            };
        }
    }

    fn find_mut(&mut self, card_id: &str) -> Option<&mut Question> {
        let id: u64 = card_id.strip_prefix(CARD_ID_PREFIX)?.parse().ok()?;
        self.questions.iter_mut().find(|q| q.id == id)
    }

    /// The person pressed an answer button (a "No" is an answer).
    pub fn answer(&mut self, card_id: &str, answer: &str) {
        if let Some(q) = self.find_mut(card_id) {
            if q.outcome == Outcome::Delivered {
                q.outcome = Outcome::Answered;
                q.answer = Some(answer.to_string());
                self.measures.answered += 1;
                self.showing = None;
            }
        }
    }

    pub fn skip(&mut self, card_id: &str) {
        if let Some(q) = self.find_mut(card_id) {
            if q.outcome == Outcome::Delivered {
                q.outcome = Outcome::Skipped;
                self.measures.skipped += 1;
                self.showing = None;
            }
        }
    }

    /// "Don't ask about this kind of thing": skips this one and switches the kind off for good.
    pub fn never(&mut self, card_id: &str) {
        let kind = self.find_mut(card_id).map(|q| q.kind);
        self.skip(card_id);
        if let Some(k) = kind {
            if !self.never_kinds.contains(&k) { self.never_kinds.push(k); }
            *self.dont_ask_counts.entry(k.as_str().to_string()).or_default() += 1;
        }
    }

    /// Undo "don't ask" from Settings → Notices.
    pub fn allow_again(&mut self, kind: Kind) { self.never_kinds.retain(|k| *k != kind); }

    /// The person typed a request into the Lens. It is a request, never an answer; the card is
    /// withdrawn (counted as skipped) and the typed text returned to the caller untouched.
    pub fn on_lens_request(&mut self) -> Option<String> {
        let id = self.showing?;
        let card = format!("{CARD_ID_PREFIX}{id}");
        self.skip(&card);
        Some(card)
    }

    /// Readable in `describe`.
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "questions": {
                "delivered": self.measures.delivered,
                "answered": self.measures.answered,
                "skipped": self.measures.skipped,
                "expired": self.measures.expired,
                "answered_per_delivered": self.measures.answer_rate(),
                "dont_ask": self.dont_ask_counts,
                "kinds_off": self.never_kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            }
        })
    }

    /// The question a card id names.
    pub fn get(&self, card_id: &str) -> Option<&Question> {
        let id: u64 = card_id.strip_prefix(CARD_ID_PREFIX)?.parse().ok()?;
        self.questions.iter().find(|q| q.id == id)
    }

    /// The last day the question may still be asked (the card is useful until its end).
    pub fn asks_until(q: &Question) -> NaiveDate { q.window().1 }

    /// Whether this card is the one on screen now.
    pub fn is_showing(&self, card_id: &str) -> bool {
        self.showing.is_some_and(|id| format!("{CARD_ID_PREFIX}{id}") == card_id)
    }

    /// The table the book lives in: one row, the whole book as JSON. Local only.
    pub fn ensure_table(conn: &rusqlite::Connection) {
        let _ = conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS question_book (
                id   INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL
            );",
        );
    }

    /// Write the book to the companion's database.
    pub fn save_db(&self, conn: &rusqlite::Connection) -> rusqlite::Result<()> {
        Self::ensure_table(conn);
        let json = serde_json::to_string(self).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        conn.execute("INSERT INTO question_book (id, json) VALUES (1, ?1) ON CONFLICT(id) DO UPDATE SET json = excluded.json", [json])?;
        Ok(())
    }

    /// Read the book back; an empty one when there is none yet or it cannot be read.
    pub fn load_db(conn: &rusqlite::Connection) -> Self {
        Self::ensure_table(conn);
        conn.query_row("SELECT json FROM question_book WHERE id = 1", [], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    /// Stored locally only, as JSON.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(path, serde_json::to_vec(self).map_err(std::io::Error::other)?)
    }
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tuesday 2026-12-15.
    fn today() -> NaiveDate { NaiveDate::from_ymd_opt(2026, 12, 15).unwrap() }
    fn cap(s: &str) -> Option<Event> { capture(s, Source::PersonTyped, today()) }
    fn d(m: u32, day: u32) -> NaiveDate { NaiveDate::from_ymd_opt(2026, m, day).unwrap() }

    const OPEN: GateInputs = GateInputs {
        interruptibility: 1.0, quiet_hours: false, over_budget: false,
        conversation_active: false, idle_seconds: 900.0,
    };
    fn idle() -> Idle { Idle { gate: OPEN, quiet_secs: 900.0, input_idle_secs: 900.0, family_off: false } }
    fn after_event() -> NaiveDate { d(12, 19) } // the day after Friday 18th

    #[test]
    fn accepts_safe_events() {
        let e = cap("I have an interview on Friday").unwrap();
        assert_eq!((e.kind, e.date), (Kind::Interview, d(12, 18)));
        let e = cap("my exam is next Tuesday").unwrap();
        assert_eq!((e.kind, e.date), (Kind::Exam, d(12, 22)));
        let e = cap("flying to Denver on the 20th").unwrap();
        assert_eq!((e.kind, e.date), (Kind::Trip, d(12, 20)));
        assert_eq!(e.words, "flying to Denver on the 20th");
    }

    #[test]
    fn refuses_the_rest() {
        for s in [
            "I have a doctor's appointment Friday",
            "I'm visiting the hospital on Friday",
            "I have a court date on Friday",
            "if I get the job",
            "if I get an interview on Friday",
            "my sister has an exam on Friday",
            "pay rent on Friday",
            "I have an interview",
            "I had an interview on Monday",
        ] {
            assert!(cap(s).is_none(), "{s}");
        }
        let pasted = "Hi,\nYour interview is on Friday.\nThanks";
        assert!(cap(pasted).is_none());
        assert!(cap("> I have an interview on Friday").is_none());
        assert!(cap("he said \"I have an interview on Friday\"").is_none());
        for src in [Source::Mail, Source::Web, Source::Tool, Source::Pasted, Source::Mind] {
            assert!(capture("I have an interview on Friday", src, today()).is_none());
        }
    }

    fn book_with_interview() -> (QuestionBook, String) {
        let mut b = QuestionBook::default();
        let id = b.note("I have an interview on Friday", Source::PersonTyped, today()).unwrap();
        (b, format!("{CARD_ID_PREFIX}{id}"))
    }

    #[test]
    fn one_question_per_event() {
        let (mut b, _) = book_with_interview();
        assert!(b.note("I have an interview on Friday", Source::PersonTyped, today()).is_none());
        assert_eq!(b.questions.len(), 1);
    }

    #[test]
    fn not_before_the_day_after_and_not_while_closed() {
        let (b, _) = book_with_interview();
        assert!(b.due(d(12, 18), &idle()).is_none(), "the day of the event");
        assert!(b.due(after_event(), &idle()).is_some());
        let closed = [
            Idle { gate: GateInputs { quiet_hours: true, ..OPEN }, ..idle() },
            Idle { gate: GateInputs { interruptibility: 0.2, ..OPEN }, ..idle() },
            Idle { gate: GateInputs { over_budget: true, ..OPEN }, ..idle() },
            Idle { gate: GateInputs { conversation_active: true, idle_seconds: 30.0, ..OPEN }, ..idle() },
            Idle { quiet_secs: 599.0, ..idle() },
            Idle { input_idle_secs: 299.0, ..idle() },
            Idle { family_off: true, ..idle() },
        ];
        for c in closed { assert!(b.due(after_event(), &c).is_none()); }
    }

    #[test]
    fn delivered_once_never_again() {
        for finish in 0..3 {
            let (mut b, id) = book_with_interview();
            let card = b.due(after_event(), &idle()).unwrap();
            assert_eq!(card.id, id);
            assert_eq!(card.answers, ["Went well", "Not great", "Still waiting"]);
            b.deliver(&id, after_event());
            assert!(b.due(after_event(), &idle()).is_none(), "showing");
            match finish { 0 => b.answer(&id, "Not great"), 1 => b.skip(&id), _ => b.never(&id) }
            assert!(b.due(after_event() + Duration::days(1), &idle()).is_none());
        }
        let (mut b, _) = book_with_interview();
        b.expire(d(12, 22));
        assert_eq!(b.measures.expired, 1);
        assert!(b.due(d(12, 22), &idle()).is_none());
    }

    #[test]
    fn at_most_one_a_day() {
        let (mut b, id) = book_with_interview();
        b.note("my exam is on Friday", Source::PersonTyped, today()).unwrap();
        b.deliver(&id, after_event());
        b.skip(&id);
        assert!(b.due(after_event(), &idle()).is_none());
        assert!(b.due(after_event() + Duration::days(1), &idle()).is_some());
    }

    #[test]
    fn a_new_request_withdraws_the_card_and_is_not_an_answer() {
        let (mut b, id) = book_with_interview();
        b.deliver(&id, after_event());
        assert_eq!(b.on_lens_request().as_deref(), Some(id.as_str()));
        assert_eq!(b.measures.answered, 0, "typed text is never an answer");
        assert_eq!(b.questions[0].outcome, Outcome::Skipped);
        assert!(b.on_lens_request().is_none());
    }

    #[test]
    fn dont_ask_switches_the_kind_off_and_can_be_undone() {
        let (mut b, id) = book_with_interview();
        b.deliver(&id, after_event());
        b.never(&id);
        assert!(b.note("I have an interview on Saturday", Source::PersonTyped, today()).is_none());
        assert_eq!(b.describe()["questions"]["dont_ask"]["interview"], 1);
        b.allow_again(Kind::Interview);
        assert!(b.note("I have an interview on Saturday", Source::PersonTyped, today()).is_some());
    }

    #[test]
    fn the_book_survives_a_restart_in_the_database() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        assert!(QuestionBook::load_db(&conn).questions.is_empty(), "nothing yet");
        let (mut b, id) = book_with_interview();
        b.note("my exam is on Friday", Source::PersonTyped, today()).unwrap();
        b.deliver(&id, after_event());
        b.never(&id);
        b.save_db(&conn).unwrap();
        b.save_db(&conn).unwrap();
        let back = QuestionBook::load_db(&conn);
        assert_eq!(back.questions.len(), 2);
        assert_eq!(back.never_kinds, vec![Kind::Interview]);
        assert_eq!(back.measures.delivered, 1);
        assert!(back.due(after_event() + Duration::days(1), &idle()).is_some(), "the exam is still to be asked");
        assert!(back.due(after_event(), &idle()).is_none(), "and today's one is spent");
        assert_eq!(back.get(&id).map(|q| q.outcome), Some(Outcome::Skipped));
    }

    #[test]
    fn measures_are_described() {
        let (mut b, id) = book_with_interview();
        b.deliver(&id, after_event());
        b.answer(&id, "Not great");
        let m = b.describe();
        assert_eq!(m["questions"]["answered_per_delivered"], 1.0);
        assert_eq!(b.questions[0].answer.as_deref(), Some("Not great"));
    }
}
