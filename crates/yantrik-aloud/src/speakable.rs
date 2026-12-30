//! One sentence made fit to be heard: no marks of Markdown, no emoji, a link as "a link", a path as "a file",
//! a long id left out, and the numbers a voice stumbles on said as a person says them.

/// The sentence as it is to be said, or `None` when nothing of it is for a person (a bare link, a hash, a mark).
pub fn speakable(sentence: &str) -> Option<String> {
    speak(sentence).0
}

/// The same, and whether something a person may need was left out of it (a formula, an id, a whole link): the screen is named for it.
pub fn speak(sentence: &str) -> (Option<String>, bool) {
    let without_code = drop_code_spans(&strip_tags(sentence));
    let (said, mut left) = crate::speech::say(&markdown_links(&without_code));
    let words: Vec<String> = said
        .split_whitespace()
        .filter_map(|w| {
            let kept = word(w);
            left |= kept.is_none();
            kept
        })
        .collect();
    let text: String = words.join(" ").chars().filter(|c| !is_mark(*c) && !is_emoji(*c)).collect();
    let text = collapse(&text);
    // Nothing to hear without two letters, or only "a link" left over.
    // A time, a number or a price alone is read as it is.
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    if (letters >= 2 || letters == 0 && is_a_short_figure(&text)) && text != "a link" && text != "a file" {
        return (Some(text), left);
    }
    (None, left || sentence.chars().any(|c| c.is_alphanumeric()) && !is_only_code(sentence))
}

/// A figure that stands alone and is read: a time, a price, a year, up to three digits. Four digits or more in one piece (or in pieces with
/// only a space or a dash between them) with no word beside them could be anybody's code: they stay on the screen.
fn is_a_short_figure(text: &str) -> bool {
    if text.contains(['$', '\u{20ac}', '\u{a3}', '\u{a5}', '\u{20b9}']) {
        return text.contains(|c: char| c.is_ascii_digit());
    }
    let year = |r: &str| r.len() == 4 && matches!(r.get(..2), Some("19" | "20"));
    let between = |c: char| matches!(c, ' ' | '-' | '\u{2010}'..='\u{2015}');
    let pieces: Vec<&str> = text.trim_end_matches(['.', ',', ';', '!', '?']).split(between).filter(|r| !r.is_empty()).collect();
    if pieces.len() > 1 && pieces.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) {
        return pieces.iter().all(|p| year(p)) || pieces.iter().map(|p| p.len()).sum::<usize>() <= 3;
    }
    let mut runs = text.split(|c: char| !c.is_ascii_digit()).filter(|r| !r.is_empty()).peekable();
    runs.peek().is_some() && runs.all(|r| r.len() <= 3 || year(r))
}

/// A text as the voice would have it, before its words are changed: tags, code and links taken out, no marks, no emoji. The judge of
/// [`crate::codes`] reads it too, so that what the voice joins is never a thing the judge did not see.
pub fn heard(text: &str) -> String {
    let line = |l: &str| markdown_links(&drop_code_spans(&strip_tags(l)));
    text.split('\n').map(line).collect::<Vec<_>>().join("\n").chars().filter(|c| !is_mark(*c) && !is_emoji(*c)).collect()
}

/// A sentence that is only a code span or a tag is no loss to a person: it was never for the ear.
fn is_only_code(sentence: &str) -> bool {
    drop_code_spans(&strip_tags(sentence)).chars().all(|c| !c.is_alphanumeric())
}

/// Tags that end a line or a part of it: a space stands for them (`Tea<br>Milk`).
const BREAKS: &[&str] = &["br", "p", "div", "li", "ul", "ol", "tr", "td", "th", "hr", "h1", "h2", "h3", "h4", "h5", "h6"];

/// HTML tags (`<b>`, `</a href="...">`, `<br/>`, `<!-- note -->`) are removed whole; a `<` that is only a sign is left alone.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let starts_a_tag = after.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
        match after.find('>').filter(|_| starts_a_tag) {
            Some(close) if !after[..close].contains('<') => {
                out.push_str(&rest[..open]);
                let name: String = after.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
                if BREAKS.contains(&name.to_ascii_lowercase().as_str()) {
                    out.push(' ');
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `code` is not read, unless it is only a plain word or two (`Settings`).
fn drop_code_spans(s: &str) -> String {
    let parts: Vec<&str> = s.split('`').collect();
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        let inside = i % 2 == 1 && i + 1 < parts.len();
        let plain = !part.is_empty() && part.split_whitespace().count() <= 2 && part.chars().all(|c| c.is_alphabetic() || c == ' ');
        if inside && !plain {
            out.push(' ');
        } else {
            out.push_str(part);
        }
    }
    out
}

/// `[words](address)` is `words`.
fn markdown_links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after.find("](").and_then(|mid| after[mid + 2..].find(')').map(|end| (mid, end))) {
            Some((mid, end)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..mid]);
                rest = &after[mid + 2 + end + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// One word, said or changed or left out.
fn word(w: &str) -> Option<String> {
    let edge = |c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | '*' | '_' | '~');
    let bare = crate::speech::trim_edge_end(w.trim_start_matches(edge), edge);
    let core = bare.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let tail = &bare[core.len()..];
    let lower = core.to_ascii_lowercase();
    if is_a_link(&lower) {
        return Some(format!("a link{tail}"));
    }
    if core.contains('@') && core.contains('.') && !core.starts_with('@') {
        return Some(format!("an address{tail}"));
    }
    if (core.starts_with('/') || core.starts_with("~/")) && core.matches('/').count() >= 2 {
        return Some(format!("a file{tail}"));
    }
    if looks_like_an_id(core) {
        return None;
    }
    if let Some(date) = iso_date(core) {
        return Some(format!("{date}{tail}"));
    }
    if let Some(num) = core.strip_suffix('%') {
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(format!("{num} percent{tail}"));
        }
    }
    if core == "&" {
        return Some("and".to_string());
    }
    Some(bare.to_string())
}

/// Endings of an address that are not file names (`docs.rs` is one, `notes.txt` is not).
const DOMAINS: &[&str] = &["com", "org", "net", "io", "dev", "app", "ai", "co", "in", "uk", "de", "fr", "gov", "edu", "info", "me", "us", "rs", "xyz", "tv", "ly", "gl"];

/// An address with or without `https`: a scheme, `www.`, `localhost`, four dotted numbers, or a name that ends as a domain does.
fn is_a_link(lower: &str) -> bool {
    if lower.contains("://") || lower.starts_with("www.") || lower.starts_with("localhost") {
        return true;
    }
    let host = lower.split(['/', ':', '?', '#']).next().unwrap_or("");
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() == 4 && labels.iter().all(|l| !l.is_empty() && l.len() <= 3 && l.chars().all(|c| c.is_ascii_digit())) {
        return true;
    }
    labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && labels.last().is_some_and(|tld| DOMAINS.contains(tld))
}

/// A hash, a uuid, a key: long, with digits among the letters (or only hex), and no space in it.
fn looks_like_an_id(w: &str) -> bool {
    let n = w.chars().count();
    if n < 12 || w.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    if w.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return false; // a phone number is said, digit by digit
    }
    let alnum = w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let digits = w.chars().filter(|c| c.is_ascii_digit()).count();
    let hex = w.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    alnum && digits > 0 && (hex || digits < n)
}

/// `2026-12-29` as "29 December 2026".
fn iso_date(w: &str) -> Option<String> {
    let mut p = w.split('-');
    let (y, m, d) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (y, m, d): (u32, usize, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    (1..=12).contains(&m).then_some(())?;
    (1..=31).contains(&d).then_some(())?;
    Some(format!("{d} {} {y}", MONTHS[m - 1]))
}

fn is_mark(c: char) -> bool {
    matches!(c, '*' | '_' | '#' | '`' | '~' | '|' | '<' | '>' | '\\' | '^' | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')
}

pub(crate) fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2190..=0x21FF | 0xFE00..=0xFE0F | 0x200D | 0x20E3 | 0x2300..=0x23FF)
}

fn collapse(s: &str) -> String {
    let mut out = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // A mark left in front of a stop (" ,") is tidied.
    for p in [" ,", " .", " !", " ?", " ;", " :"] {
        out = out.replace(p, &p[1..]);
    }
    out
}
