//! The desktop's one true line (#1524, item 8 of #1504): one sentence about the most pressing
//! card, built from the card's own data by plain code. No model writes it, so it is always true.
//!
//! Pure: `pick` chooses the card, `compose` says it. `wire::for_you` draws the result.

use chrono::{DateTime, Local, TimeZone, Timelike, Utc};
use yantrik_ipc_contracts::notifications::notice::{self, ActionKind};
use yantrik_ipc_contracts::notifications::Notification;

use crate::notice_inbox;

/// The longest a shortened name runs, in characters.
pub const MAX_NAME: usize = 28;

/// Said when nothing is pressing. It has no buttons.
pub const NOTHING: &str = "Nothing needs you right now.";
/// The line under the sentence when the card has no record of its own.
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
}

impl Line {
    pub fn nothing() -> Line {
        Line { first: NOTHING.into(), ..Line::default() }
    }
}

/// The most pressing unread card: one with a time today, soonest first; otherwise the newest.
/// `items` is the mirror's, oldest first.
pub fn pick<'a, Tz: TimeZone>(items: impl Iterator<Item = &'a Notification>, now: DateTime<Utc>, tz: &Tz) -> Option<&'a Notification> {
    let live: Vec<&Notification> = items.filter(|n| !n.read && notice_inbox::live(n, now)).collect();
    let today = now.with_timezone(tz).date_naive();
    let timed = live
        .iter()
        .filter_map(|n| time_of(n).map(|t| (t, *n)))
        .filter(|(t, _)| t.with_timezone(tz).date_naive() == today)
        .min_by_key(|(t, _)| *t)
        .map(|(_, n)| n);
    timed.or_else(|| live.last().copied())
}

/// The card's own time (the event's start, which is when the card stops being useful).
fn time_of(n: &Notification) -> Option<DateTime<Utc>> {
    let t = n.notice.as_ref()?.useful_until.as_deref()?;
    DateTime::parse_from_rfc3339(t).ok().map(|t| t.with_timezone(&Utc))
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
/// "The irrigation plan review". Anything else is kept whole up to [`MAX_NAME`] characters, cut at a
/// word and ended with an ellipsis.
pub fn shorten(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = name.to_lowercase();
    for lead in ["review of the ", "review of "] {
        if lower.starts_with(lead) {
            let rest: Vec<&str> = name[lead.len()..].split_whitespace().collect();
            if rest.is_empty() {
                break;
            }
            let head = rest[rest.len().saturating_sub(2)..].join(" ");
            return cap(&format!("The {head} review"));
        }
    }
    cap(&name)
}

/// Capped at [`MAX_NAME`] characters, at a word where there is one.
fn cap(name: &str) -> String {
    if name.chars().count() <= MAX_NAME {
        return name.to_string();
    }
    let cut: String = name.chars().take(MAX_NAME).collect();
    let at_word = name.chars().nth(MAX_NAME).is_some_and(|c| c == ' ');
    let kept = if at_word { cut.as_str() } else { cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head) };
    format!("{}\u{2026}", kept.trim_end_matches([',', ';', ':', ' ']))
}

/// The thing a card is about, from its title: what sits in quotes ("Prepared for ‘X’: …",
/// "Ready for “X”"), else the title.
fn subject(title: &str) -> String {
    for (open, close) in [('\u{2018}', '\u{2019}'), ('\u{201c}', '\u{201d}'), ('\'', '\''), ('"', '"')] {
        if let Some(start) = title.find(open) {
            let rest = &title[start + open.len_utf8()..];
            if let Some(end) = rest.rfind(close) {
                if end > 0 {
                    return rest[..end].trim().to_string();
                }
            }
        }
    }
    title.trim().to_string()
}

/// "I've read everything for it" or "I've read {n} documents for it", from the card's own receipt:
/// its line counts the sources ("…: summary, 6 sources"), and anything it names as not done about
/// them means not everything was read.
fn read_words(title: &str, body: &str) -> String {
    let n = title
        .split(|c: char| !c.is_alphanumeric())
        .collect::<Vec<_>>()
        .windows(2)
        .find(|w| w[1].starts_with("source"))
        .and_then(|w| w[0].parse::<usize>().ok());
    let short = body.to_lowercase().contains("not done") && body.to_lowercase().contains("source");
    match n {
        Some(0) | None => "I haven\u{2019}t read anything for it.".into(),
        Some(1) => "I\u{2019}ve read 1 document for it.".into(),
        Some(n) if short => format!("I\u{2019}ve read {n} documents for it."),
        Some(_) => "I\u{2019}ve read everything for it.".into(),
    }
}

/// Whether the prepared card's receipt lists a summary among what was made.
fn has_summary(title: &str) -> bool {
    let made = title.split_once(':').map_or("", |(_, made)| made).to_lowercase();
    made.split(',').any(|w| w.trim() == "summary")
}

enum Kind {
    Prepared,
    Moment,
    Calendar,
    Mind,
}

fn kind_of(n: &Notification) -> Kind {
    let Some(c) = &n.notice else { return Kind::Mind };
    let os = c.harness.id == notice::OS_HARNESS;
    if os && c.notice_id.starts_with("prepared:") {
        Kind::Prepared
    } else if os && c.notice_id.starts_with("prep:") {
        Kind::Moment
    } else if os && c.notice_id.starts_with("cal-") {
        Kind::Calendar
    } else {
        Kind::Mind
    }
}

/// Say the card. `more` is how many other live unread cards wait.
pub fn compose<Tz: TimeZone>(n: &Notification, more: usize, tz: &Tz) -> Line {
    let kind = kind_of(n);
    let thing = shorten(&subject(&crate::notification_sender::one_line(&n.title)));
    let at = time_of(n).map(|t| format!("is at {}", time_words(t, tz))).unwrap_or_else(|| "is coming up".into());
    let (first, second, did, noun) = match kind {
        Kind::Prepared => {
            let summary = has_summary(&n.title);
            let second = if summary { "and your notes are ready." } else { "and its summary isn\u{2019}t written yet." };
            (format!("{thing} {at},"), second.to_string(), read_words(&n.title, &n.body), "drafts")
        }
        Kind::Moment => (format!("{thing} {at},"), "and I can get it ready.".to_string(), UNTOUCHED.to_string(), "note"),
        Kind::Calendar => (format!("{thing} {at}."), String::new(), UNTOUCHED.to_string(), "meeting"),
        Kind::Mind => {
            let mind = crate::notifications::sender_name(n);
            let asking = n.notice.as_ref().is_some_and(|c| c.ask.is_some());
            let first = if asking { format!("{mind} is waiting for your answer on {thing}.") } else { format!("{mind} has left you a note on {thing}.") };
            (first, String::new(), UNTOUCHED.to_string(), "note")
        }
    };
    let (show, show_label) = match n.notice.as_ref() {
        Some(c) if c.more.iter().any(|a| a.kind == ActionKind::OpenFolder) => ("open_folder", format!("Show me the {noun}")),
        Some(c) if c.action.is_some() => ("open", format!("Show me the {noun}")),
        Some(c) if c.ask.is_some() => ("ask", "Show me".to_string()),
        _ => ("", String::new()),
    };
    Line { id: n.id.clone(), first, second, did, show_label, show: show.into(), more }
}

/// The whole step: the card to draw, or "Nothing needs you right now."
pub fn line<'a>(items: impl Iterator<Item = &'a Notification> + Clone, now: DateTime<Utc>) -> Line {
    let tz = Local;
    match pick(items.clone(), now, &tz) {
        Some(top) => {
            let waiting = items.filter(|n| !n.read && notice_inbox::live(n, now)).count();
            compose(top, waiting.saturating_sub(1), &tz)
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
                supersedes: None,
                action: None,
                ask: None,
                more: vec![],
                harness: NoticeHarness { id: if notice_id.starts_with("mind") { "mind".into() } else { notice::OS_HARNESS.into() }, ..Default::default() },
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

    const PREPARED_TITLE: &str = "Prepared for \u{2018}Review of the community garden irrigation plan\u{2019}: 6 sources";
    const PREPARED_BODY: &str = "Drafts are in Documents/Prepared/2026-12-01-review. Not done: no summary. Nothing was sent, posted or changed.";

    #[test]
    fn the_prepared_meeting_without_its_summary_says_exactly_this() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut n = card("p1", "prepared:e1", PREPARED_TITLE, PREPARED_BODY, Some(utc(10, 0)));
        n.notice.as_mut().unwrap().more = vec![folder()];
        let l = compose(&n, 2, &tz);
        assert_eq!(l.first, "The irrigation plan review is at 10,");
        assert_eq!(l.second, "and its summary isn\u{2019}t written yet.");
        assert_eq!(l.did, "I\u{2019}ve read everything for it.");
        assert_eq!(l.show_label, "Show me the drafts");
        assert_eq!(l.show, "open_folder");
        assert_eq!(l.more, 2);
        let all = format!("{} {} {}", l.first, l.second, l.did);
        assert!(!all.contains("Documents/") && !all.contains("Not done") && !all.contains("Good "));
    }

    #[test]
    fn the_prepared_meeting_with_its_summary_says_the_notes_are_ready() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let n = card("p1", "prepared:e1", "Prepared for \u{2018}Standup\u{2019}: summary, shot list, 4 sources", "", Some(utc(15, 30)));
        let l = compose(&n, 0, &tz);
        assert_eq!(format!("{} {}", l.first, l.second), "Standup is at 3:30 pm, and your notes are ready.");
    }

    #[test]
    fn the_did_line_counts_documents_when_not_everything_was_read() {
        assert_eq!(read_words("Prepared for \u{2018}X\u{2019}: 6 sources", "Not done: no sources beyond the first."), "I\u{2019}ve read 6 documents for it.");
        assert_eq!(read_words("Prepared for \u{2018}X\u{2019}: 1 source", ""), "I\u{2019}ve read 1 document for it.");
        assert_eq!(read_words("Prepared for \u{2018}X\u{2019}", ""), "I haven\u{2019}t read anything for it.");
    }

    #[test]
    fn the_other_kinds_each_have_a_sentence() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let moment = card("m", "prep:e1", "Get ready for \u{2018}Board meeting\u{2019}", "", Some(utc(9, 0)));
        let l = compose(&moment, 0, &tz);
        assert_eq!((l.first.as_str(), l.second.as_str()), ("Board meeting is at 9,", "and I can get it ready."));
        let cal = card("c", "cal-brief:e1:20261204T0900", "Board meeting", "", Some(utc(9, 0)));
        assert_eq!(compose(&cal, 0, &tz).first, "Board meeting is at 9.");
        let mut ask = card("a", "mind-1", "Pick a launch date", "", None);
        ask.sender = None;
        ask.notice.as_mut().unwrap().ask = Some(NoticeAction { label: "Ask".into(), kind: ActionKind::AskMind, reference: "x".into() });
        let l = compose(&ask, 0, &tz);
        assert!(l.first.ends_with(" is waiting for your answer on Pick a launch date."), "{}", l.first);
        assert_eq!(l.show, "ask");
    }

    #[test]
    fn nothing_pressing_says_so_with_no_buttons() {
        let l = line([].iter(), utc(8, 0));
        assert_eq!(l.first, "Nothing needs you right now.");
        assert!(l.show.is_empty() && l.show_label.is_empty() && l.id.is_empty());
    }

    #[test]
    fn the_soonest_card_today_comes_first_else_the_newest() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let now = utc(8, 0);
        let late = card("late", "cal-brief:a:20261204T1400", "Late", "", Some(utc(14, 0)));
        let soon = card("soon", "cal-brief:b:20261204T0900", "Soon", "", Some(utc(9, 0)));
        let tomorrow = card("tmrw", "cal-brief:c:20261205T0800", "Tomorrow", "", Some(utc(9, 0) + chrono::Duration::days(1)));
        let newest = card("newest", "mind-9", "Newest", "", None);
        let items = [late, soon, tomorrow, newest];
        assert_eq!(pick(items.iter(), now, &tz).unwrap().id, "soon");
        assert_eq!(pick(items[2..].iter(), now, &tz).unwrap().id, "newest");
        let mut read = items.clone();
        read[1].read = true;
        assert_eq!(pick(read.iter(), now, &tz).unwrap().id, "late");
    }

    #[test]
    fn names_are_shortened_the_same_way_every_time() {
        assert_eq!(shorten("Review of the community garden irrigation plan"), "The irrigation plan review");
        assert_eq!(shorten("Review of budget"), "The budget review");
        assert_eq!(shorten("Standup"), "Standup");
        assert_eq!(shorten("Prepare slides for the Monday board meeting of directors"), "Prepare slides for the\u{2026}");
        assert!(shorten("Antidisestablishmentarianism and other long words together").chars().count() <= MAX_NAME + 1);
        assert_eq!(shorten("  spaced   out  "), "spaced out");
    }

    #[test]
    fn a_title_in_quotes_is_the_subject() {
        assert_eq!(subject("Prepared for \u{2018}A \u{2018}b\u{2019} c\u{2019}: 3 sources"), "A \u{2018}b\u{2019} c");
        assert_eq!(subject("Ready for \u{201c}Demo\u{201d}"), "Demo");
        assert_eq!(subject("Plain title"), "Plain title");
    }
}
