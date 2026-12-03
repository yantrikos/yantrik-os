//! The words on the "ready" card a finished Prepare-for-me job leaves (epic #1504, item 1).
//!
//! Plain sentences only: no path, no "Not done:", no colon-labels. The card's title uses the
//! task's own short name, not its full quoted title.

/// Words that open a task's title without saying what it is about.
const LEAD_VERBS: &[&str] = &[
    "review", "prepare", "prep", "draft", "write", "plan", "finish", "send", "record", "make",
    "update", "read", "check",
];
/// Small words dropped from the front of the name.
const SKIP: &[&str] = &[
    "of", "the", "a", "an", "for", "our", "my", "your", "on", "about",
];
/// Words that end a name: what follows is detail ("plan", "meeting").
const TAIL: &[&str] = &[
    "plan", "meeting", "call", "sync", "session", "doc", "document", "draft",
];

/// The task's own short name: "Review of the community garden irrigation plan" -> "irrigation review".
/// A title of one to three words is kept as it is (lower-cased, bar a leading capital for names).
pub fn short_name(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    let words: Vec<&str> = clean
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !w.contains(['/', '\\', ':']))
        .collect();
    if words.is_empty() {
        return "your next event".into();
    }
    if words.len() <= 3 {
        return words.join(" ");
    }
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    // "<verb> [of the] ... <topic> <tail>": the verb as a noun, after the word before the tail.
    if LEAD_VERBS.contains(&lower[0].as_str()) {
        let mut body: Vec<&str> = words[1..].to_vec();
        while body
            .last()
            .is_some_and(|w| TAIL.contains(&w.to_lowercase().as_str()))
            && body.len() > 1
        {
            body.pop();
        }
        let topic = body
            .iter()
            .rev()
            .find(|w| !SKIP.contains(&w.to_lowercase().as_str()))
            .copied();
        if let Some(topic) = topic {
            return format!("{} {}", topic.to_lowercase(), lower[0]);
        }
    }
    words.iter().take(4).copied().collect::<Vec<_>>().join(" ")
}

/// "Ready for your irrigation review".
pub fn card_title(task: &str) -> String {
    format!("Ready for your {}", short_name(task))
}

/// "6 sources gathered. The summary isn't written yet." The second sentence only when it is true.
pub fn card_body(sources: usize, has_summary: bool) -> String {
    let first = match sources {
        0 => "No sources were found.".to_string(),
        1 => "1 source gathered.".to_string(),
        n => format!("{n} sources gathered."),
    };
    if has_summary {
        first
    } else {
        format!("{first} The summary isn\u{2019}t written yet.")
    }
}

/// What the "Why you got this" disclosure says, ahead of why the card came.
pub const NOTHING_CHANGED: &str = "Nothing was sent, posted or changed.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_name_comes_from_the_task() {
        assert_eq!(
            short_name("Review of the community garden irrigation plan"),
            "irrigation review"
        );
        assert_eq!(
            card_title("Review of the community garden irrigation plan"),
            "Ready for your irrigation review"
        );
        assert_eq!(short_name("Dentist"), "Dentist");
        assert_eq!(short_name(""), "your next event");
        assert!(!card_title("Record the 60 s demo video").contains('\''));
    }

    #[test]
    fn the_second_sentence_only_when_there_is_no_summary() {
        assert_eq!(
            card_body(6, false),
            "6 sources gathered. The summary isn\u{2019}t written yet."
        );
        assert_eq!(card_body(6, true), "6 sources gathered.");
        assert_eq!(card_body(1, true), "1 source gathered.");
    }

    #[test]
    fn no_path_and_no_labels() {
        for (n, s) in [(0, false), (3, true), (6, false)] {
            let b = card_body(n, s);
            assert!(
                !b.contains('/') && !b.contains("Not done") && !b.contains(':'),
                "{b}"
            );
        }
        let t = card_title("Plan /home/p/x: the thing for Q4 launch review");
        assert!(!t.contains('/') && !t.contains(':'), "{t}");
    }
}
