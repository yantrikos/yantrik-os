//! A page's bytes as text: by the charset the server or the page names, and otherwise as UTF-8
//! with replacement characters. Never an error.

use encoding_rs::{Encoding, UTF_8};

/// How far from the end of a cut page a tag may begin and still be taken for unfinished.
const TAG_REACH: usize = 4096;

/// The type in a `Content-Type` value, lowercase and without its parameters.
pub(crate) fn media_type(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

/// The `charset` parameter of a `Content-Type` value.
fn charset_of(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|part| {
        let (name, value) = part.split_once('=')?;
        name.trim().eq_ignore_ascii_case("charset").then(|| value.trim().trim_matches('"'))
    })
}

/// The charset a page names in its first kilobyte (`<meta charset=…>`, or `http-equiv` with a
/// `content` that has one).
fn charset_in(body: &[u8]) -> Option<String> {
    let head: String = body[..body.len().min(1024)].iter().map(|b| b.to_ascii_lowercase() as char).collect();
    let at = head.find("charset")? + "charset".len();
    let rest = head[at..].trim_start().strip_prefix('=')?.trim_start().trim_start_matches(['"', '\'']);
    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')).collect();
    (!name.is_empty()).then_some(name)
}

/// `body` as text. A byte-order mark wins, then the server's charset, then the page's own, and
/// when none is known it is read as UTF-8; what is not valid in the charset becomes U+FFFD.
///
/// With `cut`, `body` is the beginning of something longer: a character that is unfinished at its end
/// is left out, not made into a replacement character, and so is a tag that is unfinished, for an
/// HTML page. What is read is then what the page says up to there. A tag is unfinished only when it
/// begins in the last [`TAG_REACH`] bytes, with a letter, `/` or `!` after the `<`: a `<` in the text
/// (`5 < 6`, a script) is not one, however far back the last `>` is.
pub fn decode(body: &[u8], content_type: &str, cut: bool) -> String {
    let named = charset_of(content_type).map(str::to_string).or_else(|| {
        let html = media_type(content_type) != "text/plain";
        html.then(|| charset_in(body)).flatten()
    });
    let encoding = named.and_then(|name| Encoding::for_label(name.as_bytes())).unwrap_or(UTF_8);
    let mut decoder = encoding.new_decoder();
    let mut text = String::with_capacity(decoder.max_utf8_buffer_length(body.len()).unwrap_or(body.len()));
    // `last` false holds an unfinished character back; true makes a replacement character of it.
    let (_, _, _) = decoder.decode_to_string(body, &mut text, !cut);
    if cut && media_type(content_type) != "text/plain" {
        if let Some(open) = text.rfind('<').filter(|open| unfinished_tag(&text, *open)) {
            text.truncate(open);
        }
    }
    text
}

/// Whether the `<` at `open` begins a tag that the end of `text` cuts off.
fn unfinished_tag(text: &str, open: usize) -> bool {
    let starts_a_tag = text[open + 1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!'));
    starts_a_tag && text.len() - open <= TAG_REACH && !text[open..].contains('>')
}
