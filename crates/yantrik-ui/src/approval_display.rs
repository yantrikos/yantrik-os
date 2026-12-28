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
    Some(visible(&text).replace('“', "\\u201c").replace('”', "\\u201d"))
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

pub(super) fn for_card(card: &Card, confirmed: bool, destructive: bool, exactly: &str) -> Display {
    let verified = &card.verified;
    let who = verified.who();
    let matches = !card.requester.is_empty() && (card.requester == verified.agent || card.requester == who);
    let trusted = confirmed
        && matches
        && verified.discrepancies.is_empty()
        && !verified.from_terminal
        && ((verified.mind_by_pid && !verified.attached_mind.is_empty())
            || yantrik_ipc_transport::owner::is_installed_desktop_binary(&verified.exe));
    let asker = if trusted {
        format!("{} asks.", visible(&who))
    } else {
        String::new()
    };
    let summary = visible(&card.summary);
    let action = summary.trim_end_matches(['.', '?']).to_string();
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
    // A published first sentence can lead, but cannot stand in for a binding.
    // Keep the original facts, warning, command and exact rows on every other card.
    let complete = !action.is_empty()
        && !summary.contains('…')
        && !card.open_ended
        && card.wording.asker.is_empty()
        && card.wording.confirm.is_empty();
    let title = if complete && !action.ends_with('!') {
        format!("{action}?")
    } else {
        summary
    };
    let no_args = card.args.is_empty() || card.args == ["(no arguments)"];
    let compact = trusted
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
        && card.app != "shell"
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

/// The store already orders its short tail by creation time with the live card last.
/// Keep every record and link. Only resolved rows before the current turn fold away.
pub(super) fn group_earlier(
    rows: &mut [crate::ApprovalRequest],
    start: Option<std::time::Instant>,
    raised: impl Fn(&str) -> Option<std::time::Instant>,
) {
    let n = rows
        .iter()
        .take_while(|r| !r.decision.is_empty() && start.is_none_or(|t| raised(&r.id).is_some_and(|at| at < t)))
        .count();
    for row in &mut rows[..n] {
        row.earlier_count = n as i32;
    }
}

#[cfg(test)]
#[path = "approval_display_tests.rs"]
mod tests;
