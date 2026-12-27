//! A page's bytes as text: by the charset the server or the page names, and otherwise as UTF-8
//! with replacement characters. Never an error.

use encoding_rs::{Encoding, UTF_8};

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
pub fn decode(body: &[u8], content_type: &str) -> String {
    let named = charset_of(content_type).map(str::to_string).or_else(|| {
        let html = media_type(content_type) != "text/plain";
        html.then(|| charset_in(body)).flatten()
    });
    let encoding = named.and_then(|name| Encoding::for_label(name.as_bytes())).unwrap_or(UTF_8);
    encoding.decode(body).0.into_owned()
}
