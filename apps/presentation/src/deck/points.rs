//! A slide's body as the page draws it: its lines as points, its columns, its cards. The body
//! stays the plain text the person typed; nothing here changes it.

/// One line of a body: `Head: text` gives both, any other line is text alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub head: String,
    pub text: String,
}

/// The most cards one slide holds.
pub const MOST_CARDS: usize = 4;

/// A head is a name, not a sentence.
const HEAD_CHARS: usize = 32;
const HEAD_WORDS: usize = 5;

/// The lines of `body` that say something, without the list marks a person or a Mind types.
pub fn points(body: &str) -> Vec<Point> {
    body.lines().map(point).filter(|p| !p.text.is_empty()).collect()
}

/// The lines of `body` in two columns, and how many of them are in the left one. A blank line
/// says where the right column begins; with none, the lines are shared out.
pub fn columns(body: &str) -> (Vec<Point>, usize) {
    let all = points(body);
    let left = match body.trim().split_once("\n\n") {
        Some((left, _)) => points(left).len(),
        None => all.len().div_ceil(2),
    };
    (all, left)
}

fn point(line: &str) -> Point {
    let line = line.trim();
    let line = ["- ", "* ", "\u{2022} "].iter().find_map(|mark| line.strip_prefix(mark)).unwrap_or(line).trim();
    match line.split_once(": ") {
        Some((head, text)) if names_something(head) => Point { head: head.trim().into(), text: text.trim().into() },
        _ => Point { head: String::new(), text: line.into() },
    }
}

fn names_something(head: &str) -> bool {
    let head = head.trim();
    !head.is_empty()
        && head.chars().count() <= HEAD_CHARS
        && head.split_whitespace().count() <= HEAD_WORDS
        && !head.contains(['"', '\u{201c}', '\u{2018}', '.', '?', '!'])
}

/// How many words `text` holds, as a person counts them.
pub fn words(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_a_name_in_front_has_a_head_and_a_sentence_has_none() {
        assert_eq!(points("Everyday: calendar, notes"), [Point { head: "Everyday".into(), text: "calendar, notes".into() }]);
        for plain in [
            "Every action has a grade",
            "\u{201c}Remind me: call at five\u{201d}",
            "See https://yantrikos.com",
            "At 10:30 we start",
            "This is a whole sentence of many words: and it goes on",
            "Nothing after it:",
        ] {
            assert_eq!(points(plain), [Point { head: String::new(), text: plain.into() }]);
        }
    }

    #[test]
    fn empty_lines_and_list_marks_are_not_drawn() {
        let drawn: Vec<String> = points("- one\n\n* two\n  \u{2022} three\n").into_iter().map(|p| p.text).collect();
        assert_eq!(drawn, ["one", "two", "three"]);
        assert!(points(" \n\n").is_empty());
    }

    #[test]
    fn a_blank_line_begins_the_right_column_and_without_one_the_lines_are_shared_out() {
        assert_eq!(columns("a\n\nb\nc\nd").1, 1);
        assert_eq!(columns("a\nb\nc").1, 2);
        assert_eq!(columns("").1, 0);
    }

    #[test]
    fn words_are_counted_as_a_person_counts_them() {
        assert_eq!(words("Open with the curve."), 4);
        assert_eq!(words("  one \u{2014} two \n"), 2);
        assert_eq!(words(""), 0);
    }
}
