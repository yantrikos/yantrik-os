//! The words on the "ready" card a finished Prepare-for-me job leaves (epic #1504, item 1).
//!
//! Plain sentences only: no path, no "Not done:", no colon-labels. The card's title uses the
//! task's own title, as the person wrote it (control characters removed, cut at 40 characters).

/// The longest title the card shows, in characters.
const MAX_TITLE: usize = 40;

/// The task's title as the person wrote it: control characters removed, whitespace collapsed, and
/// cut at a word boundary at 40 characters with "\u{2026}". Never reworded or reordered.
pub fn short_name(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let full = words.join(" ");
    if full.chars().count() <= MAX_TITLE {
        return full;
    }
    let mut out = String::new();
    for w in words {
        let next = if out.is_empty() {
            w.chars().count()
        } else {
            out.chars().count() + 1 + w.chars().count()
        };
        if next > MAX_TITLE {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        // One word longer than the limit: cut it where the limit falls.
        out = full.chars().take(MAX_TITLE).collect();
    }
    format!("{out}\u{2026}")
}

/// `Ready for \u{201c}Prepare slides for Monday board meeting\u{201d}`; "Ready for your next event" when untitled.
pub fn card_title(task: &str) -> String {
    let name = short_name(task);
    if name.is_empty() {
        "Ready for your next event".into()
    } else {
        format!("Ready for \u{201c}{name}\u{201d}")
    }
}

/// "6 sources gathered, 6 read. The summary isn't written yet." The read count is the receipt the
/// desktop's one true line reads back, so it is stated only as counted; the last sentence only when
/// it is true.
pub fn card_body(sources: usize, read: usize, has_summary: bool) -> String {
    let first = match sources {
        0 => "No sources were found.".to_string(),
        1 => format!("1 source gathered, {} read.", read.min(1)),
        n => format!("{n} sources gathered, {} read.", read.min(n)),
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
    fn the_title_is_the_persons_own_never_reordered() {
        for t in [
            "Prepare slides for Monday board meeting",
            "1:1 with Maya",
            "Pitch deck review with investors",
            "Launch prep for Show HN",
        ] {
            assert_eq!(short_name(t), t);
            assert_eq!(card_title(t), format!("Ready for \u{201c}{t}\u{201d}"));
        }
        assert_eq!(
            card_title("Review of the community garden irrigation plan"),
            "Ready for \u{201c}Review of the community garden\u{2026}\u{201d}"
        );
    }

    #[test]
    fn a_long_title_is_cut_at_a_word_boundary() {
        let long = "Prepare the quarterly planning review for the whole leadership group and every regional lead across the company this autumn season";
        assert!(long.chars().count() > 100);
        let n = short_name(long);
        assert_eq!(n, "Prepare the quarterly planning review\u{2026}");
        let body = n.strip_suffix('\u{2026}').unwrap();
        assert!(body.chars().count() <= 40 && long.starts_with(body));
        assert!(long[body.len()..].starts_with(' '));
        let one = "x".repeat(120);
        assert_eq!(short_name(&one).chars().count(), 41);
    }

    #[test]
    fn control_characters_and_spacing_are_cleaned() {
        assert_eq!(short_name("  Dentist\n\t  visit\u{7} "), "Dentist visit");
    }

    #[test]
    fn an_empty_title() {
        assert_eq!(card_title(""), "Ready for your next event");
        assert_eq!(card_title(" \n "), "Ready for your next event");
    }

    #[test]
    fn a_path_in_the_title_is_kept_as_written() {
        assert_eq!(
            card_title("Plan /home/p/x: Q4 launch"),
            "Ready for \u{201c}Plan /home/p/x: Q4 launch\u{201d}"
        );
    }

    #[test]
    fn the_second_sentence_only_when_there_is_no_summary() {
        assert_eq!(
            card_body(6, 6, false),
            "6 sources gathered, 6 read. The summary isn\u{2019}t written yet."
        );
        assert_eq!(card_body(6, 4, true), "6 sources gathered, 4 read.");
        assert_eq!(card_body(1, 1, true), "1 source gathered, 1 read.");
    }

    #[test]
    fn no_path_and_no_labels() {
        for (n, s) in [(0, false), (3, true), (6, false)] {
            let b = card_body(n, n, s);
            assert!(
                !b.contains('/') && !b.contains("Not done") && !b.contains(':'),
                "{b}"
            );
        }
    }
}
