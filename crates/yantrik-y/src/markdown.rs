//! The bubble draws plain text, so the small markdown an answer may carry is taken out of it:
//! `**bold**`, `_italic_`, `` `code` ``, headings, and `[text](link)` (the text stays; the link is
//! never followed or shown). Applied to the whole answer on every redraw, so a half-streamed
//! `**bo` loses its marker at once and never shows asterisks.

/// `text` with its markdown markers removed. Never longer than `text`, and the same on plain text.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&line_plain(line));
    }
    out
}

fn line_plain(line: &str) -> String {
    // A heading: the hashes and the space after them go.
    let hashes = line.chars().take_while(|c| *c == '#').count();
    let rest = if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        &line[hashes + 1..]
    } else {
        line
    };
    // A bullet written `* item` keeps a plain bullet.
    let (lead, rest) = match rest.strip_prefix("* ") {
        Some(r) => ("• ", r),
        None => ("", rest),
    };
    let chars: Vec<char> = rest.chars().collect();
    let mut out = String::from(lead);
    let mut i = 0;
    let mut open: Option<char> = None;
    let mut doubled = false;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '*' | '_' if next == Some(c) => {
                doubled = true;
                i += 2;
            }
            // The first half of a closing `**`, still streaming.
            '*' if doubled && open.is_none() && i + 1 == chars.len() => i += 1,
            '`' => i += 1,
            // A single * or _ is a marker only against a word: `a_b` and `2 * 3` are left alone.
            '*' | '_' if open == Some(c) && i > 0 && !chars[i - 1].is_whitespace() => {
                open = None;
                i += 1;
            }
            '*' | '_'
                if open.is_none()
                    && next.is_some_and(|n| !n.is_whitespace())
                    && (i == 0 || !chars[i - 1].is_alphanumeric())
                    && chars[i + 1..]
                        .windows(2)
                        .any(|w| w[1] == c && !w[0].is_whitespace()) =>
            {
                open = Some(c);
                i += 1;
            }
            '[' => match link_at(&chars, i) {
                Some((text, end)) => {
                    out.push_str(&text);
                    i = end;
                }
                None => {
                    out.push(c);
                    i += 1;
                }
            },
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// `[text](target)` at `at`: the text and the index after the closing parenthesis.
fn link_at(chars: &[char], at: usize) -> Option<(String, usize)> {
    let close = at + chars[at..].iter().position(|c| *c == ']')?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = close + 2 + chars[close + 2..].iter().position(|c| *c == ')')?;
    Some((chars[at + 1..close].iter().collect(), end + 1))
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn bold_italic_and_code_lose_their_markers() {
        assert_eq!(plain("a **bold** word"), "a bold word");
        assert_eq!(plain("a __bold__ word"), "a bold word");
        assert_eq!(plain("an *italic* word"), "an italic word");
        assert_eq!(plain("run `cargo test` now"), "run cargo test now");
        assert_eq!(plain("**One.** Then **two.**"), "One. Then two.");
    }

    #[test]
    fn a_half_streamed_marker_never_shows_asterisks() {
        assert_eq!(plain("It is **bo"), "It is bo");
        assert_eq!(plain("It is **bold*"), "It is bold");
        assert_eq!(plain("**"), "");
    }

    #[test]
    fn headings_bullets_and_links_are_plain() {
        assert_eq!(plain("## Why\nbecause"), "Why\nbecause");
        assert_eq!(plain("* one\n* two"), "• one\n• two");
        assert_eq!(
            plain("see [the docs](https://example.org/x) now"),
            "see the docs now"
        );
        assert_eq!(plain("[not a link] (really)"), "[not a link] (really)");
    }

    #[test]
    fn plain_text_is_left_alone() {
        for t in [
            "2 * 3 = 6",
            "snake_case_name",
            "a_b",
            "50% of 3 * 4",
            "no markers",
            "",
        ] {
            assert_eq!(plain(t), t, "{t}");
        }
    }
}
