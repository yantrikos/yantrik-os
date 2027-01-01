//! Presentation only. The approval store still binds, expires and consumes the same request.
use crate::approval_wording::visible;
use crate::approvals::Card;
use crate::control_web::{FETCH_QUESTION, FETCH_QUESTION_PURPOSE, SEARCH_QUESTION, SEARCH_QUESTION_PURPOSE};

pub(super) struct Display {
    pub title: String,
    pub context: String,
    pub action: String,
    pub compact: bool,
    pub web: bool,
}

// The web actions bind exactly two sorted rows, each one canonical JSON string.
// Refuse the shortcut for extra fields, a cut value or alternative encodings.
fn field(row: &str, name: &str) -> Option<String> {
    let raw = row.strip_prefix(name)?.strip_prefix(": ")?;
    let text: String = serde_json::from_str(raw).ok()?;
    if text.trim().is_empty() || serde_json::to_string(&text).ok()? != raw {
        return None;
    }
    Some(if name == "words" { quoted_words(&text) } else { visible(&text) })
}

fn quoted_words(text: &str) -> String {
    crate::plain_ask::quoted(text)
}

fn web_question(card: &Card) -> Option<(String, String)> {
    if card.app != "shell"
        || card.grade != "sensitive"
        || card.open_ended
        || card.can_session
        || !card.target.is_empty()
        || !card.explained.is_empty()
        || !card.wording.confirm.is_empty()
    {
        return None;
    }
    let [first, second] = card.args.as_slice() else { return None };
    match (card.action.as_str(), card.purpose.as_str()) {
        (SEARCH_QUESTION, SEARCH_QUESTION_PURPOSE) => {
            let place = field(first, "goes_to")?;
            let words = field(second, "words")?;
            let destination = match place.as_str() {
                "DuckDuckGo, and Google if that fails" => "DuckDuckGo, or to Google if that fails",
                "Groq, or DuckDuckGo and Google if that fails" => "Groq, or to DuckDuckGo and Google if that fails",
                "your SearXNG" => "your SearXNG",
                _ => return None,
            };
            Some((
                format!("Search the web for “{words}”?"),
                format!("The words go to {destination}."),
            ))
        }
        (FETCH_QUESTION, FETCH_QUESTION_PURPOSE) => {
            let address = field(first, "address")?;
            let reason = field(second, "why_you_are_asked")?;
            if !crate::control_web::known_reason(&reason) {
                return None;
            }
            // control_web already applied the address rules. Do not shorten or decode it.
            Some(("Read this page?".into(), format!("{address}\nYou’re asked because {reason}.")))
        }
        _ => None,
    }
}

// Showing a file, the mind's own browser and moving an event ask in plain words (#2166), only for a call
// understood whole; the grant is bound to the same call, and the card keeps its rows and its explanation.
fn plain_question(card: &Card, destructive: bool) -> Option<crate::plain_ask::Plain> {
    if destructive || card.session || card.open_ended || !card.wording.asker.is_empty() || !card.wording.confirm.is_empty() {
        return None;
    }
    match (card.app.as_str(), card.action.as_str()) {
        ("shell", "files_open") => crate::plain_ask::open_file(&card.args, &opens_in_browser),
        ("browser", "go") => crate::plain_ask::browse(&card.args),
        ("shell", "show_web_page") => crate::plain_ask::show_page(&card.args),
        // What the calendar said when the request came in, born with this card, never asked here.
        ("calendar", "update_event") => crate::plain_move::move_event(&card.args, &|_| card.was.clone(), chrono::Local::now().date_naive()),
        _ => None,
    }
}

/// Whether the person's own choice for a file of this name is the browser (`mime_dispatch::classify_with`, the rule `files_open` opens by).
#[cfg(not(test))]
fn opens_in_browser(name: &str) -> bool {
    let installed = crate::apps::Catalogue::shared().get();
    let defaults = crate::mime_dispatch::MimeDefaults::read();
    matches!(crate::mime_dispatch::classify_with(name, &defaults, &installed), crate::mime_dispatch::FileAction::Browser)
}

/// A test's machine: the browser opens pages, unless the test says the person chose another app.
#[cfg(test)]
thread_local! {
    static CHOSEN_OTHER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn opens_in_browser(_: &str) -> bool {
    !CHOSEN_OTHER.with(std::cell::Cell::get)
}

// Use only canonical surface ids compiled into the desktop. Aliases and the
// installed catalogue may include entries supplied by third-party applications.
fn shipped_name(app: &str) -> Option<&'static str> {
    static APPS: std::sync::OnceLock<Vec<crate::surfaces::Declared>> = std::sync::OnceLock::new();
    APPS.get_or_init(|| crate::surfaces::declared(&crate::surfaces::shipped()))
        .iter()
        .find(|entry| entry.id == app && !entry.title.trim().is_empty())
        .map(|entry| entry.title.as_str())
}

/// Whether `said` is the catalogue's `name`, alone or with the version the bridge puts behind it ("Yantrik Mind 1.0"). Any other word
/// after the name makes it another name.
fn is_named(said: &str, name: &str) -> bool {
    said == name
        || said.strip_prefix(name).and_then(|rest| rest.strip_prefix(' ')).is_some_and(|version| {
            version.len() <= 20 && version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        })
}

fn asker(card: &Card, confirmed: bool) -> Option<String> {
    let v = &card.verified;
    let (id, name) = v.catalogue_identity.as_ref()?;
    let agent = crate::agents::AgentId(v.agent.clone());
    if !confirmed || !v.mind_by_pid || v.from_terminal || !v.discrepancies.is_empty()
        || id.is_empty() || id != agent.harness() || name.trim().is_empty()
        || name != &v.attached_mind || (card.requester != v.agent && !is_named(&card.requester, name))
    {
        return None;
    }
    Some(format!("{} asks.", visible(name)))
}

// Only shorten a delete when Calendar checks every displayed fact against the
// event. The opaque id alone is never a title. Keep the full request in Details.
fn deletion(card: &Card, destructive: bool, today: chrono::NaiveDate) -> Option<String> {
    if card.app != "calendar" || !card.explained.is_empty() {
        return None;
    }
    match card.action.as_str() {
        "delete_event" if destructive && !card.can_session && matches!(card.grade.as_str(), "sensitive" | "dangerous")
            && crate::approvals::unrecoverable(&card.purpose) => {}
        "delete_own_event" if card.grade == "standard" => {}
        _ => return None,
    }
    let valid_id = |row: &str| row.strip_prefix("id: ").is_some_and(|id| !id.trim().is_empty() && !id.contains('…'));
    // Title + date alone can name a timed event too. Only the complete
    // id binding checks for all-day when the time is absent.
    let (date, title, time, all_day) = match card.args.as_slice() {
        [date, title] => (date, title, None, false),
        [date, id, title] if valid_id(id) => (date, title, None, true),
        [date, time, title] => (date, title, Some(time), false),
        [date, id, time, title] if valid_id(id) => (date, title, Some(time), false),
        _ => return None,
    };
    let date = date.strip_prefix("date: ")?;
    let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    if day.to_string() != date {
        return None;
    }
    let title = title.strip_prefix("title: ")?;
    if title.trim().is_empty() || title.contains('…') {
        return None;
    }
    // On a real desktop a call with an id has Calendar's own name for that id beside it (`control_approvals::target_line`:
    // id 01a2… is “Dentist, Thu 31 Dec 16:00”). It must be the event that the question names, else the long card stays.
    let named = |line: &str| line.starts_with("id ") && line.split_once(" is “").is_some_and(|(_, name)| name.starts_with(title));
    if !card.target.is_empty() && !named(&card.target) {
        return None;
    }
    let when = if let Some(row) = time {
        let clock = row.strip_prefix("time: ")?;
        if chrono::NaiveTime::parse_from_str(clock, "%H:%M").ok()?.format("%H:%M").to_string() != clock {
            return None;
        }
        format!(" at {clock}")
    } else {
        String::new()
    };
    let all_day = if all_day { " all day" } else { "" };
    let date = if (0..=7).contains(&(day - today).num_days()) {
        day.format("%A, %-d %B").to_string()
    } else {
        crate::plain_move::day_words(day, today)
    };
    let question = format!("Delete “{}”{all_day} on {date}{when}?", quoted_words(title));
    (question.chars().count() <= 120).then_some(question)
}

pub(super) fn for_card(card: &Card, confirmed: bool, destructive: bool, exactly: &str) -> Display {
    let asker = asker(card, confirmed);
    let trusted = asker.is_some();
    let asker = asker.unwrap_or_default();
    let summary = visible(&card.summary);
    let action = if card.session {
        format!("{}.{}", card.app, card.action)
    } else {
        summary.trim_end_matches(['.', '?']).to_string()
    };
    // Keep the exact command, source and warnings on the full card.
    if card.app == "shell" && card.action == "agent_run" && card.open_ended && !card.session && !destructive
        && crate::approval_bounds::command_row(&card.args).is_some()
        && card.wording.confirm.is_empty() && card.wording.asker.is_empty()
    {
        return Display { title: "Run this command?".into(), context: String::new(), action, compact: false, web: false };
    }
    if let Some((title, facts)) = web_question(card) {
        let context = if !trusted {
            facts
        } else if card.action == FETCH_QUESTION {
            format!("{asker}\n{facts}")
        } else {
            format!("{asker} {facts}")
        };
        return Display {
            title,
            context,
            action,
            compact: trusted,
            web: true,
        };
    }
    if let Some(plain) = plain_question(card, destructive) {
        // The path or the address stands on a line of its own under the asker, whole.
        let context = if trusted { format!("{asker}\n{}", plain.facts) } else { plain.facts };
        return Display { title: plain.title, context, action, compact: trusted, web: false };
    }
    // A published first sentence can lead, but cannot stand in for a binding.
    // Keep the original facts, warning, command and exact rows on every other card.
    let complete = !action.is_empty()
        && !summary.contains('…')
        && !card.open_ended
        && card.wording.asker.is_empty()
        && card.wording.confirm.is_empty();
    let app = shipped_name(&card.app);
    if trusted && complete {
        if let Some(title) = deletion(card, destructive, chrono::Local::now().date_naive()) {
            return Display { title, context: asker, action, compact: true, web: false };
        }
    }
    let title = if complete && !action.ends_with('!') {
        match app {
            Some(name) => format!("{action} in {name}?"),
            None => format!("{action}?"),
        }
    } else {
        summary
    };
    let no_args = card.args.is_empty() || card.args == ["(no arguments)"];
    let compact = trusted
        && (card.app == "shell" || app.is_some())
        && complete
        && !destructive
        && no_args
        && card.target.is_empty()
        && card.explained.is_empty()
        && !card.app.starts_with("terminal");
    // On a strict card the final review stays beside the button. Also show a short
    // binding next to the question, so a person can tell which event or file it is
    // before reading through the source. Never substitute a shortened preview.
    let context = if compact {
        asker
    } else if trusted
        && complete
        && app.is_some()
        && !card.app.starts_with("terminal")
        && !exactly.is_empty()
        && exactly.chars().count() <= 120
    {
        exactly.to_owned()
    } else {
        String::new()
    };
    Display {
        title,
        context,
        action,
        compact,
        web: false,
    }
}

/// This only affects the Lens transcript. A pending card must always remain reachable,
/// even when a new chat began after it was raised. The approval store is never cleared.
pub(super) fn group_earlier(
    rows: &mut Vec<crate::ApprovalRequest>,
    start: Option<std::time::Instant>,
    chat: Option<std::time::Instant>,
    decided: impl Fn(&str) -> Option<std::time::Instant>,
) {
    if let Some(boundary) = chat {
        // By when it was decided: a card raised before New chat and answered in it leaves its line there.
        rows.retain(|r| r.decision.is_empty() || decided(&r.id).is_some_and(|at| at >= boundary));
    }
    let decisions = rows.iter().take_while(|r| !r.decision.is_empty()).count();
    let n = match start {
        Some(turn) => rows[..decisions].iter().take_while(|r| decided(&r.id).is_some_and(|at| at < turn)).count(),
        // A finished turn keeps its last decision in view until the next one starts.
        None => decisions.saturating_sub(1),
    };
    for (i, row) in rows.iter_mut().enumerate() {
        row.earlier_count = if i < n { n as i32 } else { 0 };
    }
}

#[cfg(test)]
#[path = "approval_display_tests.rs"]
mod tests;
