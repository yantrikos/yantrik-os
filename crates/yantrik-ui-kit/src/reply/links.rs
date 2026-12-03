//! Where a link goes, shown before it is pressed. The links are found by the parser Slint itself
//! reads markdown with (`pulldown-cmark`, the same options), so the destination read here is the
//! one `link-clicked` hands on; the host is read by the `url` parser the opener uses
//! (the shell's `open_url::normalized`). Shown host and opened host are one parse of one string.

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use url::Url;

/// A link's destination as a web address: `http` or `https` with a host. Anything else is not
/// one, and is not opened.
pub fn web_link(dest: &str) -> Option<Url> {
    let url = Url::parse(dest.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some()).then_some(url)
}

/// What the person is shown of a web address: its host, and its port when it is not the default
/// (an IDN is punycode, an IPv6 host keeps its brackets).
pub fn host_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// Backslash-escape the marks markdown reads, so text put back into markdown is read as itself.
pub fn escaped(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if "\\`*_[]()<>&!#~|{}+".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

fn same_address(text: &str, dest: &str) -> bool {
    text.trim().trim_end_matches('/') == dest.trim().trim_end_matches('/')
}

/// `markdown` with each link's real target written after it: `[Guide](https://docs.example.com/x)`
/// reads "Guide (docs.example.com)". A link whose words are its own address, and an autolink to a
/// web address, are left as they are. A link that is not a web address is not a link any more: its
/// words stay as plain text, followed by "(not a web link)". Images and code are untouched.
///
/// The note goes in at the byte where the parser says the link ends, never inside its
/// destination, so a `)` in the address, an escaped `]`, a reference link or `<...>` all hold.
/// Not muted: `StyledText` colours a span only with a literal colour, which the theme tokens rule out.
pub fn show_link_targets(markdown: &str) -> String {
    let parser = Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH).into_offset_iter();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    // The open link: its range, destination, kind, and the words inside it.
    let mut open: Option<(std::ops::Range<usize>, String, LinkType, String)> = None;
    for (event, range) in parser {
        match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                open = Some((range, dest_url.to_string(), link_type, String::new()));
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, _, _, words)) = open.as_mut() {
                    words.push_str(&t);
                }
            }
            Event::End(TagEnd::Link) => {
                let Some((range, dest, kind, words)) = open.take() else {
                    continue;
                };
                match web_link(&dest) {
                    Some(url) => {
                        let own = matches!(kind, LinkType::Autolink) || same_address(&words, &dest);
                        if !own {
                            let end = range.end;
                            edits.push((end..end, format!(" ({})", escaped(&host_label(&url)))));
                        }
                    }
                    None => edits.push((range, format!("{} (not a web link)", escaped(&words)))),
                }
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(markdown.len());
    let mut at = 0;
    for (range, text) in edits {
        out.push_str(&markdown[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&markdown[at..]);
    out
}
