//! A long answer as Telegram takes it: messages of 4096 characters, cut at line ends.

/// The most one message holds. Telegram counts UTF-16 units: an emoji is two.
pub const MOST_UNITS: usize = 4096;
/// The most messages one answer is sent as.
pub const MOST_MESSAGES: usize = 3;
/// What ends the last message when more was written.
pub const NOT_ALL: &str = "\n(The rest did not fit here.)";

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Where `text` is cut so that what stands before it is at most `room` units: after the last line
/// that fits, else the last word, else the last character.
fn cut_at(text: &str, room: usize) -> usize {
    let mut used = 0;
    let end = text
        .char_indices()
        .find(|(_, c)| {
            used += c.len_utf16();
            used > room
        })
        .map_or(text.len(), |(at, _)| at);
    let head = &text[..end];
    ['\n', ' '].iter().find_map(|sign| head.rfind(*sign).filter(|at| !head[..*at].trim().is_empty())).unwrap_or(end)
}

/// `text` in at most [`MOST_MESSAGES`] messages. None for a text with nothing in it.
pub fn messages(text: &str) -> Vec<String> {
    let mut rest = text.trim();
    let mut out = Vec::new();
    while !rest.trim().is_empty() {
        if units(rest) <= MOST_UNITS {
            out.push(rest.to_string());
            break;
        }
        let last = out.len() + 1 == MOST_MESSAGES;
        let at = cut_at(rest, if last { MOST_UNITS - units(NOT_ALL) } else { MOST_UNITS });
        let head = rest[..at].trim_end();
        if last {
            out.push(format!("{head}{NOT_ALL}"));
            break;
        }
        out.push(head.to_string());
        // Only what it was cut at goes: the next line keeps its indent.
        rest = rest[at..].strip_prefix(' ').unwrap_or_else(|| rest[at..].trim_start_matches('\n'));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_answer_is_one_message_and_an_empty_one_is_none() {
        assert_eq!(messages("  At nine: the dentist.\n"), ["At nine: the dentist."]);
        assert!(messages(" \n ").is_empty());
    }

    #[test]
    fn a_long_one_is_cut_where_a_line_ends() {
        let line = format!("{}\n", "a".repeat(99));
        let sent = messages(&line.repeat(70));
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|m| units(m) <= MOST_UNITS && m.lines().all(|l| l.len() == 99)), "no line is cut");
        assert_eq!(sent.iter().map(|m| m.lines().count()).sum::<usize>(), 70, "and none is lost");
    }

    #[test]
    fn an_emoji_counts_as_the_two_units_telegram_counts() {
        let sent = messages(&"\u{1F600}".repeat(3000));
        assert_eq!(sent.len(), 2);
        assert_eq!(units(&sent[0]), MOST_UNITS, "2048 of them, though they are 8192 bytes");
    }

    #[test]
    fn what_does_not_fit_in_three_is_said() {
        let sent = messages(&"word ".repeat(5000));
        assert_eq!(sent.len(), MOST_MESSAGES);
        assert!(sent.iter().all(|m| units(m) <= MOST_UNITS));
        assert!(sent[2].ends_with(NOT_ALL) && !sent[1].contains(NOT_ALL));
        assert!(sent[0].ends_with("word"), "no word is cut");
    }
}
