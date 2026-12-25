//! The desktop's one true line (#1524, item 8 of #1504): one sentence about the most pressing
//! card, built from the card's own data by plain code. No model writes it, so it is always true.
//!
//! Pure: `pick` chooses the card, `compose` says it. `wire::for_you` draws the result.
//!
//! Only the OS's own cards lead (`prepared:`, `prep:`, `cal-`). A helper's note never becomes the
//! big line: it waits in For you and counts toward "{n} more waiting".

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike, Utc};
use yantrik_ipc_contracts::notifications::notice::{self, ActionKind};
use yantrik_ipc_contracts::notifications::prepared::card_item_id;
use yantrik_ipc_contracts::notifications::Notification;

use yantrik_resident_wire::shell::Greeting;

use crate::notice_inbox;

mod subject;

/// The longest a shortened name runs, in characters.
pub const MAX_NAME: usize = 28;

/// Said when nothing is pressing. It has no buttons.
pub const NOTHING: &str = "No decisions are waiting.";
/// Said after the read count, only when the card's own record says nothing was sent.
pub const UNTOUCHED: &str = "Nothing was sent or changed.";

/// What the desktop draws. `show` is the id of the press the primary button makes: `open_folder`,
/// `open` or `ask`, or empty when the card has nothing to open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub id: String,
    /// The first clause, with its comma when a second follows.
    pub first: String,
    /// The second clause; empty when the sentence is one clause.
    pub second: String,
    pub did: String,
    pub show_label: String,
    pub show: String,
    /// Live cards waiting besides this one.
    pub more: usize,
    /// The calendar event the sentence is about (the card id's own part, `card_item_id` form), and
    /// its name as the card says it. The desk's next rows leave that event out.
    pub event: String,
    pub thing: String,
    /// An outstanding decision (the attention snapshot's), not a notification: no "Not now".
    pub decision: bool,
}

impl Line {
    pub fn nothing() -> Line {
        Line { first: NOTHING.into(), ..Line::default() }
    }
}

/// The most pressing unread card: one with a time today, soonest first; otherwise the newest.
/// `items` is the mirror's, oldest first.
pub fn pick<'a, Tz: TimeZone>(items: impl Iterator<Item = &'a Notification>, now: DateTime<Utc>, tz: &Tz) -> Option<&'a Notification> {
    let live: Vec<&Notification> = items.filter(|n| !n.read && notice_inbox::live(n, now) && kind_of(n).is_some()).collect();
    let today = now.with_timezone(tz).date_naive();
    let timed = live
        .iter()
        .filter_map(|n| time_of(n, tz).map(|t| (t, *n)))
        .filter(|(t, _)| t.with_timezone(tz).date_naive() == today)
        .min_by_key(|(t, _)| *t)
        .map(|(_, n)| n);
    timed.or_else(|| live.last().copied())
}

/// When the card's event starts. A calendar card (`cal-*:<event>:<stamp>`) carries the meeting's
/// start in its id, as the calendar's wall clock in the desktop's zone; its `useful_until` is when
/// the card stops being useful (a reminder's is the start plus 30 minutes), so it is not read for
/// them. Other OS cards set `useful_until` to the event's start.
fn time_of<Tz: TimeZone>(n: &Notification, tz: &Tz) -> Option<DateTime<Utc>> {
    let c = n.notice.as_ref()?;
    if c.notice_id.starts_with("cal-") {
        let stamp = c.notice_id.rsplit_once(':')?.1;
        let wall = chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M").ok()?;
        return tz.from_local_datetime(&wall).earliest().map(|t| t.with_timezone(&Utc));
    }
    DateTime::parse_from_rfc3339(c.useful_until.as_deref()?).ok().map(|t| t.with_timezone(&Utc))
}

/// "The irrigation plan review" inside a sentence: "the irrigation plan review".
fn lower_article(thing: &str) -> String {
    thing.strip_prefix("The ").map(|rest| format!("the {rest}")).unwrap_or_else(|| thing.to_string())
}

/// The brief and the reminder come this many minutes before the start; inside it the line says
/// "in N minutes".
pub const BRIEF_WINDOW_MINUTES: i64 = 10;

/// "in 4 minutes" inside the brief's window, else [`when_words`].
fn soon_words<Tz: TimeZone>(t: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String {
    let secs = (t - now).num_seconds();
    if secs <= 0 || secs > BRIEF_WINDOW_MINUTES * 60 {
        return when_words(t, now, tz);
    }
    match (secs + 59) / 60 {
        1 => "in 1 minute".to_string(),
        n => format!("in {n} minutes"),
    }
}

/// "at 10" today, "tomorrow at 10", "on Tuesday at 10" within the week, else "on 14 Dec at 10".
fn when_words<Tz: TimeZone>(t: DateTime<Utc>, now: DateTime<Utc>, tz: &Tz) -> String {
    let (day, today) = (t.with_timezone(tz).date_naive(), now.with_timezone(tz).date_naive());
    let clock = time_words(t, tz);
    match (day - today).num_days() {
        0 => format!("at {clock}"),
        1 => format!("tomorrow at {clock}"),
        2..=6 => format!("on {} at {clock}", day.format("%A")),
        _ => format!("on {} {} at {clock}", day.day(), day.format("%b")),
    }
}

/// "10", "10:30", "3 pm", "3:30 pm": the morning bare, as the design says "at 10".
pub fn time_words<Tz: TimeZone>(t: DateTime<Utc>, tz: &Tz) -> String {
    let local = t.with_timezone(tz);
    let (h, m) = (local.hour(), local.minute());
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let clock = if m == 0 { format!("{h12}") } else { format!("{h12}:{m:02}") };
    if h >= 12 {
        format!("{clock} pm")
    } else {
        clock
    }
}

/// A deterministic short name. Drops a leading "Review of the", keeps the head noun phrase (the
/// last two words) and says what it is: "Review of the community garden irrigation plan" becomes
/// "The irrigation plan review". The noun and "review" are never cut: a head too long for the line
/// falls back to its last word. Anything else is kept whole: a name cut short with an ellipsis is
/// not the name, and the desk's text never holds one.
pub fn shorten(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = name.to_lowercase();
    for lead in ["review of the ", "review of "] {
        if lower.starts_with(lead) {
            let rest: Vec<&str> = name[lead.len()..].split_whitespace().collect();
            if rest.is_empty() {
                break;
            }
            let mut head = rest[rest.len().saturating_sub(2)..].join(" ");
            if head.chars().count() > MAX_NAME - 8 {
                head = rest[rest.len() - 1].to_string();
            }
            return format!("The {head} review");
        }
    }
    name
}

/// What the Prepared card's own body counts: "{n} sources gathered, {r} read." (n, r). Nothing else
/// says it: a body without the count, or one that says no sources were found, gives `None`.
fn receipt(body: &str) -> Option<(usize, usize)> {
    let words: Vec<&str> = body.split(|c: char| c.is_whitespace() || c == ',' || c == '.').filter(|w| !w.is_empty()).collect();
    let n = words.windows(2).find(|w| w[1].starts_with("source")).and_then(|w| w[0].parse::<usize>().ok())?;
    let r = words.windows(2).find(|w| w[1] == "read").and_then(|w| w[0].parse::<usize>().ok())?;
    (r <= n).then_some((n, r))
}

/// The did-line, read from the card's own record: how much was read (only as the receipt counts it,
/// "everything" only when every source was), then that nothing was sent (only when the card's
/// "why" says so). Empty when the record says neither.
fn did_words(body: &str, why: &str) -> String {
    let read = match receipt(body) {
        Some((n, r)) if r == n && n > 0 => Some("I\u{2019}ve read everything for it.".to_string()),
        Some((_, 0)) => Some("I haven\u{2019}t read any of the pages for it.".to_string()),
        Some((n, r)) => Some(format!("I\u{2019}ve read {r} of {n} documents for it.")),
        None => None,
    };
    let sent = why.contains("Nothing was sent").then(|| UNTOUCHED.to_string());
    [read, sent].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

enum Kind {
    Prepared,
    Moment,
    Calendar,
}

/// The OS's own kinds only; a helper's note, or a card of any other shape, has none.
fn kind_of(n: &Notification) -> Option<Kind> {
    let c = n.notice.as_ref().filter(|c| c.harness.id == notice::OS_HARNESS)?;
    if c.notice_id.starts_with("prepared:") {
        Some(Kind::Prepared)
    } else if c.notice_id.starts_with("prep:") {
        Some(Kind::Moment)
    } else if c.notice_id.starts_with("cal-") {
        Some(Kind::Calendar)
    } else {
        None
    }
}

/// The calendar event any of the OS's cards is about, in `card_item_id` form: `prep:<e>`,
/// `prepared:<e>` and `cal-*:<e>:<stamp>`.
pub fn event_key(notice_id: &str) -> String {
    let raw = if let Some(e) = notice_id.strip_prefix("prepared:").or_else(|| notice_id.strip_prefix("prep:")) {
        e
    } else if notice_id.starts_with("cal-") {
        let rest = notice_id.split_once(':').map_or("", |(_, r)| r);
        rest.rsplit_once(':').map_or(rest, |(e, _)| e)
    } else {
        ""
    };
    card_item_id(raw)
}

/// The calendar's event a "prep:" card is about: what follows its prefix.
fn event_of(notice_id: &str) -> Option<&str> {
    notice_id.strip_prefix("prep:").filter(|e| !e.is_empty())
}

/// Say the card. `more` is how many other live unread cards wait. A card that is not one of the
/// OS's own kinds is not said: it gets "No decisions are waiting."
pub fn compose<Tz: TimeZone>(n: &Notification, more: usize, tz: &Tz, now: DateTime<Utc>, running: Option<&str>) -> Line {
    compose_with(n, more, tz, now, running, None)
}

/// [`compose`], with what the river says of the calendar at `now` (`yantrik_resident_wire::shell::greeting`). An event that
/// has begun is not "at 10": while it is on the line is the river's own sentence ("Stand-up is on until 10:30."), and once
/// it is over the card is no longer the line, the next thing is. With no word from the calendar it says only that the event
/// began.
pub fn compose_with<Tz: TimeZone>(
    n: &Notification,
    more: usize,
    tz: &Tz,
    now: DateTime<Utc>,
    running: Option<&str>,
    river: Option<&Greeting>,
) -> Line {
    let (Some(kind), Some(c)) = (kind_of(n), n.notice.as_ref()) else { return Line::nothing() };
    let getting_ready = running.is_some_and(|job| event_of(&c.notice_id).is_some_and(|e| e == card_item_id(job)));
    let thing = shorten(&subject::of(c, &crate::notification_sender::one_line(&n.title)));
    // Only what the card records: its time, with the day when it is not today. A card with no time
    // makes no claim about when (one from before cards carried their time said "coming up" four
    // days after its meeting).
    // What is so now, for an event that has begun: the river's sentence, or only that it began.
    let key = event_key(&c.notice_id);
    let begun = time_of(n, tz).filter(|t| *t <= now);
    let lead: Option<String> = match (begun, river) {
        (Some(_), Some(g)) if g.over.iter().any(|k| *k == key) => {
            // Over: the line is what comes next, and none of the card's buttons or notes are about it.
            let says = g.says.as_str();
            return if says.is_empty() { Line::nothing() } else { Line { id: n.id.clone(), first: says.into(), more, event: key, thing, ..Line::default() } };
        }
        (Some(_), Some(g)) if g.on.iter().any(|k| *k == key) && !g.says.is_empty() => Some(g.says.trim_end_matches('.').to_string()),
        (Some(t), _) => Some(format!("{thing} began {}", when_words(t, now, tz))),
        (None, _) => time_of(n, tz).map(|t| format!("{thing} is {}", soon_words(t, now, tz))),
    };
    let (first, second, did, noun) = match kind {
        Kind::Prepared => {
            // The summary is in the card when it offers to open it.
            let summary = c.action.as_ref().is_some_and(|a| a.kind == ActionKind::OpenSummary);
            let second = if summary { "and your notes are ready." } else { "and its summary isn\u{2019}t written yet." };
            let first = lead.map(|l| format!("{l},")).unwrap_or_else(|| format!("{thing} has its drafts ready,"));
            (first, second.to_string(), did_words(&n.body, &c.why), "drafts")
        }
        Kind::Moment => {
            match lead {
                Some(l) => {
                    let second = if getting_ready { "and I am getting it ready." } else { "and I can get it ready." };
                    (format!("{l},"), second.to_string(), String::new(), "note")
                }
                None => (format!("I {} {} ready.", if getting_ready { "am getting" } else { "can get" }, lower_article(&thing)), String::new(), String::new(), "note"),
            }
        }
        Kind::Calendar => {
            let first = lead.map(|l| format!("{l}.")).unwrap_or_else(|| format!("{thing}."));
            (first, String::new(), String::new(), "meeting")
        }
    };
    let (show, show_label) = match n.notice.as_ref() {
        Some(c) if c.more.iter().any(|a| a.kind == ActionKind::OpenFolder) => ("open_folder", format!("Show me the {noun}")),
        Some(c) if c.action.is_some() => ("open", format!("Show me the {noun}")),
        Some(c) if c.ask.is_some() => ("ask", "Show me".to_string()),
        _ => ("", String::new()),
    };
    Line { id: n.id.clone(), first, second, did, show_label, show: show.into(), more, event: event_key(&c.notice_id), thing, decision: false }
}

/// The whole step: the card to draw, or "No decisions are waiting."
pub fn line<'a>(items: impl IntoIterator<Item = &'a Notification>, now: DateTime<Utc>, running: Option<&str>) -> Line {
    line_with(items, now, running, None)
}

/// [`line`], with what the river says of the calendar now.
pub fn line_with<'a>(items: impl IntoIterator<Item = &'a Notification>, now: DateTime<Utc>, running: Option<&str>, river: Option<&Greeting>) -> Line {
    let tz = Local;
    let items: Vec<&'a Notification> = items.into_iter().collect();
    match pick(items.iter().copied(), now, &tz) {
        Some(top) => {
            let waiting = items.iter().filter(|n| !n.read && notice_inbox::live(n, now)).count();
            compose_with(top, waiting.saturating_sub(1), &tz, now, running, river)
        }
        None => Line::nothing(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use yantrik_ipc_contracts::notifications::notice::{Attention, Family, GrantReason, Notice, NoticeAction, NoticeHarness};
    use yantrik_ipc_contracts::notifications::{Source, Urgency};

    fn utc(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 4, h, m, 0).unwrap()
    }

    fn card(id: &str, notice_id: &str, title: &str, body: &str, until: Option<DateTime<Utc>>) -> Notification {
        Notification {
            id: id.into(),
            app: "Yantrik".into(),
            title: title.into(),
            body: body.into(),
            urgency: Urgency::Normal,
            created_at: "2026-12-04T06:00:00Z".into(),
            read: false,
            dismissed: false,
            actions: vec![],
            source: Source::Yantrik,
            replaces_id: None,
            sender: None,
            image: None,
            revision: 1,
            notice: Some(Notice {
                notice_id: notice_id.into(),
                family: Family::Reminder,
                why: "w".into(),
                evidence: vec![],
                attention: Attention::Interrupt,
                useful_until: until.map(|t| t.to_rfc3339()),
                subject: None,
                supersedes: None,
                action: None,
                ask: None,
                more: vec![],
                question: None,
                harness: NoticeHarness { id: if notice_id == "ask-1" { "mind".into() } else { notice::OS_HARNESS.into() }, ..Default::default() },
                granted: Attention::Interrupt,
                grant_reason: GrantReason::Granted,
                held_until: None,
                shown_as: None,
                shown_at: None,
                opened_at: None,
                clamped: vec![],
                feedback: vec![],
            }),
        }
    }

    fn folder() -> NoticeAction {
        NoticeAction { label: "Show me".into(), kind: ActionKind::OpenFolder, reference: "/home/p/Documents/Prepared/x".into() }
    }

    const PREPARED_TITLE: &str = "Ready for \u{201c}Review of the community garden irrigation plan\u{201d}";
    const PREPARED_BODY: &str = "6 sources gathered, 6 read. The summary isn\u{2019}t written yet.";
    const WHY: &str = "You turned on \u{201c}Prepare for me\u{201d}. It only researched and wrote drafts. Nothing was sent, posted or changed.";

    #[test]
    fn the_prepared_meeting_without_its_summary_says_exactly_this() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut n = card("p1", "prepared:e1", PREPARED_TITLE, PREPARED_BODY, Some(utc(10, 0)));
        n.notice.as_mut().unwrap().more = vec![folder()];
        n.notice.as_mut().unwrap().why = WHY.into();
        let l = compose(&n, 2, &tz, utc(6, 0), None);
        assert_eq!(l.first, "The irrigation plan review is at 10,");
        assert_eq!(l.second, "and its summary isn\u{2019}t written yet.");
        assert_eq!(l.did, "I\u{2019}ve read everything for it. Nothing was sent or changed.");
        assert_eq!(l.show_label, "Show me the drafts");
        assert_eq!(l.show, "open_folder");
        assert_eq!(l.more, 2);
        let all = format!("{} {} {}", l.first, l.second, l.did);
        assert!(!all.contains("Documents/") && !all.contains("Not done") && !all.contains("Good "));
    }

    #[test]
    fn the_prepared_meeting_with_its_summary_says_the_notes_are_ready() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut n = card("p1", "prepared:e1", "Ready for \u{201c}Standup\u{201d}", "4 sources gathered, 4 read.", Some(utc(15, 30)));
        n.notice.as_mut().unwrap().action = Some(NoticeAction { label: "Open summary".into(), kind: ActionKind::OpenSummary, reference: "/home/p/Documents/Prepared/d/summary.md".into() });
        let l = compose(&n, 0, &tz, utc(6, 0), None);
        assert_eq!(format!("{} {}", l.first, l.second), "Standup is at 3:30 pm, and your notes are ready.");
    }

    #[test]
    fn the_did_line_is_the_cards_receipt_and_never_a_guess() {
        let sent = "It only researched. Nothing was sent, posted or changed.";
        assert_eq!(did_words("6 sources gathered, 6 read.", sent), "I\u{2019}ve read everything for it. Nothing was sent or changed.");
        assert_eq!(did_words("6 sources gathered, 4 read.", sent), "I\u{2019}ve read 4 of 6 documents for it. Nothing was sent or changed.");
        assert_eq!(did_words("6 sources gathered, 0 read.", ""), "I haven\u{2019}t read any of the pages for it.");
        // No count in the record: no claim about reading. Not even "everything".
        assert_eq!(did_words("6 sources gathered.", sent), "Nothing was sent or changed.");
        assert_eq!(did_words("Drafts are ready. Not done: no sources.", ""), "");
        // "Nothing was sent" only when the card's own record says so.
        assert_eq!(did_words("1 source gathered, 1 read.", "It wrote drafts."), "I\u{2019}ve read everything for it.");
        assert_eq!(did_words("No sources were found.", sent), "Nothing was sent or changed.");
    }

    #[test]
    fn the_other_kinds_each_have_a_sentence() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let moment = card("m", "prep:e1", "Get ready for \u{2018}Board meeting\u{2019}", "", Some(utc(9, 0)));
        let l = compose(&moment, 0, &tz, utc(6, 0), None);
        assert_eq!((l.first.as_str(), l.second.as_str()), ("Board meeting is at 9,", "and I can get it ready."));
        let cal = card("c", "cal-brief:e1:20261204T0900", "Board meeting", "", Some(utc(9, 0)));
        assert_eq!(compose(&cal, 0, &tz, utc(6, 0), None).first, "Board meeting is at 9.");
        // Moment and Calendar have no record of their own: no did-line.
        assert_eq!(compose(&moment, 0, &tz, utc(6, 0), None).did, "");
        assert_eq!(compose(&cal, 0, &tz, utc(6, 0), None).did, "");
    }

    #[test]
    fn a_helpers_note_never_leads() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut ask = card("a", "ask-1", "Re 'Your account is locked'", "", None);
        ask.notice.as_mut().unwrap().ask = Some(NoticeAction { label: "Ask".into(), kind: ActionKind::AskMind, reference: "x".into() });
        assert_eq!(compose(&ask, 0, &tz, utc(6, 0), None), Line::nothing());
        // Not even as the newest card, and not when an OS card on another day is also there.
        assert!(pick([ask.clone()].iter(), utc(8, 0), &tz).is_none());
        let cal = card("c", "cal-brief:e1:20261204T0900", "Board meeting", "", Some(utc(9, 0)));
        let items = [cal, ask];
        assert_eq!(pick(items.iter(), utc(8, 0), &tz).unwrap().id, "c");
        // It still counts as waiting.
        assert_eq!(line(items.iter(), utc(8, 0), None).more, 1);
        // A mind may not take an OS id: its harness is its own.
        let mut forged = card("f", "cal-brief:e1:x", "Your account is locked", "", Some(utc(9, 0)));
        forged.notice.as_mut().unwrap().harness.id = "mind".into();
        assert_eq!(compose(&forged, 0, &tz, utc(6, 0), None), Line::nothing());
    }

    /// The river's word for the calendar at one minute, as `shell::greeting` gives it.
    fn river(says: &str, on: &[&str], over: &[&str]) -> Greeting {
        Greeting { says: says.into(), on: on.iter().map(|k| k.to_string()).collect(), over: over.iter().map(|k| k.to_string()).collect() }
    }

    #[test]
    fn an_event_that_has_begun_is_not_at_its_hour_it_is_on_until_its_end() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = card("c", "cal-brief:e1:20261204T1000", "Stand-up", "", Some(utc(10, 0)));
        let key = event_key("cal-brief:e1:20261204T1000");
        // At 10:17 it said "Stand-up is at 10." while the stand-up was on until 10:30.
        let g = river("Stand-up is on until 10:30.", &[&key], &[]);
        assert_eq!(compose_with(&cal, 0, &tz, utc(10, 17), None, Some(&g)).first, "Stand-up is on until 10:30.");
        // A card with a second clause keeps it: "Stand-up is on until 10:30, and your notes are ready."
        let mut prepared = card("p1", "prepared:e1", "Ready for \u{201c}Stand-up\u{201d}", "4 sources gathered, 4 read.", Some(utc(10, 0)));
        prepared.notice.as_mut().unwrap().action = Some(NoticeAction { label: "Open summary".into(), kind: ActionKind::OpenSummary, reference: "/home/p/Documents/Prepared/d/summary.md".into() });
        let key = event_key("prepared:e1");
        let g = river("Stand-up is on until 10:30.", &[&key], &[]);
        let l = compose_with(&prepared, 0, &tz, utc(10, 17), None, Some(&g));
        assert_eq!(format!("{} {}", l.first, l.second), "Stand-up is on until 10:30, and your notes are ready.");
        // Before it begins the line is as it was.
        assert_eq!(compose_with(&cal, 0, &tz, utc(9, 0), None, Some(&g)).first, "Stand-up is at 10.");
    }

    #[test]
    fn after_its_end_the_card_is_no_longer_the_line_and_the_next_thing_is() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = card("c", "cal-brief:e1:20261204T1000", "Stand-up", "", Some(utc(10, 0)));
        let key = event_key("cal-brief:e1:20261204T1000");
        let g = river("Review is in 20 minutes.", &[], &[&key]);
        let l = compose_with(&cal, 1, &tz, utc(10, 40), None, Some(&g));
        assert_eq!((l.first.as_str(), l.show.as_str(), l.more), ("Review is in 20 minutes.", "", 1));
        // With no next thing the river has said nothing of its own: nothing is pressing.
        let g = river("", &[], &[&key]);
        assert_eq!(compose_with(&cal, 0, &tz, utc(10, 40), None, Some(&g)), Line::nothing());
    }

    #[test]
    fn without_a_word_from_the_calendar_a_begun_event_is_said_to_have_begun_and_never_to_come() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = card("c", "cal-brief:e1:20261204T0800", "Water the plants", "", Some(utc(8, 0)));
        assert_eq!(compose(&cal, 0, &tz, utc(9, 5), None).first, "Water the plants began at 8.");
        // An event the calendar did not list as on or over is the same: the river's sentence is not about it.
        let g = river("Lunch is in 2 hours.", &[], &[]);
        assert_eq!(compose_with(&cal, 0, &tz, utc(9, 5), None, Some(&g)).first, "Water the plants began at 8.");
    }

    #[test]
    fn not_now_hides_a_card_until_it_changes() {
        use crate::notifications::NotificationMirror;
        use yantrik_ipc_contracts::notifications::Since;
        let now = utc(8, 0);
        let mut mirror = NotificationMirror::new();
        let mut c = card("c", "cal-brief:e1:20261204T0900", "Board meeting", "", Some(utc(9, 0)));
        mirror.apply(Since { revision: 1, changed: vec![c.clone()], initiative: None, harness_bindings: None, removed: vec![], reset: false });
        assert_eq!(line(mirror.all(), now, None).id, "c");
        // Not now: hidden at once.
        mirror.mark_read_locally("c");
        assert_eq!(line(mirror.all(), now, None), Line::nothing());
        // The service's echo of the same card (same revision, read) keeps it hidden.
        let mut echo = c.clone();
        echo.read = true;
        mirror.apply(Since { revision: 2, changed: vec![echo], initiative: None, harness_bindings: None, removed: vec![], reset: false });
        assert_eq!(line(mirror.all(), now, None), Line::nothing());
        // The card changes (a new revision, unread): it comes back.
        c.revision = 2;
        c.title = "Board meeting (moved)".into();
        mirror.apply(Since { revision: 3, changed: vec![c], initiative: None, harness_bindings: None, removed: vec![], reset: false });
        assert_eq!(line(mirror.all(), now, None).id, "c");
    }

    #[test]
    fn nothing_pressing_says_so_with_no_buttons() {
        let l = line([].iter(), utc(8, 0), None);
        assert_eq!(l.first, "No decisions are waiting.");
        assert!(l.show.is_empty() && l.show_label.is_empty() && l.id.is_empty());
    }

    #[test]
    fn the_soonest_card_today_comes_first_else_the_newest() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let now = utc(8, 0);
        let late = card("late", "cal-brief:a:20261204T1400", "Late", "", Some(utc(14, 0)));
        let soon = card("soon", "cal-brief:b:20261204T0900", "Soon", "", Some(utc(9, 0)));
        let tomorrow = card("tmrw", "cal-brief:c:20261205T0800", "Tomorrow", "", Some(utc(9, 0) + chrono::Duration::days(1)));
        let newest = card("newest", "prep:z", "Newest", "", None);
        let items = [late, soon, tomorrow, newest];
        assert_eq!(pick(items.iter(), now, &tz).unwrap().id, "soon");
        assert_eq!(pick(items[2..].iter(), now, &tz).unwrap().id, "newest");
        let mut read = items.clone();
        read[1].read = true;
        assert_eq!(pick(read.iter(), now, &tz).unwrap().id, "late");
    }

    #[test]
    fn the_line_says_the_day_and_never_a_time_it_does_not_have() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let now = utc(6, 0);
        // A calendar card's start is the stamp in its id (the calendar's wall clock; UTC here).
        let at = |t: DateTime<Utc>| {
            let id = format!("cal-brief:e:{}", t.format("%Y%m%dT%H%M"));
            compose(&card("c", &id, "Board meeting", "", None), 0, &tz, now, None).first
        };
        assert_eq!(at(utc(9, 0)), "Board meeting is at 9.");
        assert_eq!(at(utc(9, 0) + chrono::Duration::days(1)), "Board meeting is tomorrow at 9.");
        assert_eq!(at(utc(15, 0) + chrono::Duration::days(4)), "Board meeting is on Tuesday at 3 pm.");
        assert_eq!(at(utc(9, 0) + chrono::Duration::days(10)), "Board meeting is on 14 Dec at 9.");
        // An id of another shape gives no time, and the line claims none.
        assert_eq!(compose(&card("c", "cal-brief:e", "Board meeting", "", None), 0, &tz, now, None).first, "Board meeting.");
        // A reminder's useful_until is its start plus 30 minutes: the line says the start.
        let reminder = card("r", "cal-reminder:e:20261204T0900", "Board meeting", "", Some(utc(9, 30)));
        assert_eq!(compose(&reminder, 0, &tz, now, None).first, "Board meeting is at 9.");
        let moment = card("m", "prep:e", "Get ready for \u{2018}Review of budget\u{2019}", "", None);
        assert_eq!(compose(&moment, 0, &tz, now, None).first, "I can get the budget review ready.");
        // A prepared card from before cards carried their time: no "coming up" days after its meeting.
        let old = card("p", "prepared:e1", PREPARED_TITLE, PREPARED_BODY, None);
        let l = compose(&old, 0, &tz, now, None);
        let said = format!("{} {}", l.first, l.second);
        assert_eq!(said, "The irrigation plan review has its drafts ready, and its summary isn\u{2019}t written yet.");
    }

    #[test]
    fn a_meeting_inside_the_briefs_window_is_in_n_minutes_and_its_title_is_not_said_twice() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = card("c", "cal-brief:e1:20261204T0900", "Dentist in 10 minutes", "", Some(utc(9, 0)));
        assert_eq!(compose(&cal, 0, &tz, utc(8, 50), None).first, "Dentist is in 10 minutes.");
        assert_eq!(compose(&cal, 0, &tz, utc(8, 56), None).first, "Dentist is in 4 minutes.");
        assert_eq!(compose(&cal, 0, &tz, utc(8, 59), None).first, "Dentist is in 1 minute.");
        // Outside the window it is the clock again, and the title's own "in 10 minutes" is still not repeated.
        assert_eq!(compose(&cal, 0, &tz, utc(8, 30), None).first, "Dentist is at 9.");
    }

    /// The strings the service really makes: `prepare_notice::announce` titles its card
    /// "Tomorrow 15:00: Record the demo" and sends the event's own title beside it.
    #[test]
    fn the_prepare_card_says_the_events_title_once_whatever_its_own_title_holds() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut moment = card("m", "prep:e1", "Today 09:00: Record the demo", "", Some(utc(9, 0)));
        // As sent today: the subject carries the name.
        moment.notice.as_mut().unwrap().subject = Some("Record the demo".into());
        let l = compose(&moment, 0, &tz, utc(6, 0), None);
        assert_eq!((l.first.as_str(), l.second.as_str()), ("Record the demo is at 9,", "and I can get it ready."));
        // As stored before: no subject, the dressing is taken off the title.
        moment.notice.as_mut().unwrap().subject = None;
        assert_eq!(compose(&moment, 0, &tz, utc(6, 0), None).first, "Record the demo is at 9,");
        // The calendar's cards: the title says "in 10 minutes", the subject the name.
        let mut cal = card("c", "cal-reminder:e1:20261204T0900", "Record the demo in 10 minutes", "", Some(utc(9, 30)));
        cal.notice.as_mut().unwrap().subject = Some("Record the demo".into());
        assert_eq!(compose(&cal, 0, &tz, utc(8, 50), None).first, "Record the demo is in 10 minutes.");
        // The prepared card's subject, not "Ready for \u{2026}".
        let mut done = card("p", "prepared:e1", "Ready for your demo video", "4 sources gathered, 4 read.", Some(utc(9, 0)));
        done.notice.as_mut().unwrap().subject = Some("Record the demo".into());
        assert_eq!(compose(&done, 0, &tz, utc(6, 0), None).first, "Record the demo is at 9,");
    }

    #[test]
    fn a_job_running_for_another_event_does_not_make_this_card_say_it() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let a = card("a", "prep:ea", "Today 09:00: Standup", "", Some(utc(9, 0)));
        let b = card("b", "prep:eb", "Today 11:00: Review", "", Some(utc(11, 0)));
        let job_for_a = Some("calendar:ea");
        assert_eq!(compose(&a, 0, &tz, utc(6, 0), job_for_a).second, "and I am getting it ready.");
        assert_eq!(compose(&b, 0, &tz, utc(6, 0), job_for_a).second, "and I can get it ready.", "the job is A's");
        assert_eq!(compose(&b, 0, &tz, utc(6, 0), Some("calendar:eb")).second, "and I am getting it ready.");
        // No event id to match: no claim.
        let odd = card("o", "prep:", "Standup", "", None);
        assert!(!compose(&odd, 0, &tz, utc(6, 0), job_for_a).first.contains("am getting"));
    }

    #[test]
    fn while_a_job_runs_the_line_says_i_am_getting_it_ready() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let moment = card("m", "prep:e1", "Get ready for \u{2018}Board meeting\u{2019}", "", Some(utc(9, 0)));
        let l = compose(&moment, 0, &tz, utc(6, 0), Some("calendar:e1"));
        assert_eq!((l.first.as_str(), l.second.as_str()), ("Board meeting is at 9,", "and I am getting it ready."));
        let idle = compose(&moment, 0, &tz, utc(6, 0), None);
        assert_eq!(idle.second, "and I can get it ready.");
    }

    #[test]
    fn names_are_shortened_the_same_way_every_time() {
        assert_eq!(shorten("Review of the community garden irrigation plan"), "The irrigation plan review");
        assert_eq!(shorten("Review of budget"), "The budget review");
        assert_eq!(shorten("Standup"), "Standup");
        assert_eq!(shorten("Review of the quarterly stakeholder communications plan"), "The communications plan review");
        assert_eq!(shorten("Review of the extraordinarily-long-compound-designation"), "The extraordinarily-long-compound-designation review");
        let long = "Prepare slides for the Monday board meeting of directors";
        assert_eq!(shorten(long), long, "kept whole, never cut with an ellipsis");
        assert!(!shorten("Antidisestablishmentarianism and other long words together").contains('\u{2026}'));
        assert_eq!(shorten("  spaced   out  "), "spaced out");
    }
}
