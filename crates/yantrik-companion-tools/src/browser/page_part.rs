//! One part of a page's text, cut to what the way to the mind can carry (#2049, web 3b).
//!
//! A part was 20,000 characters, but a mind's harness keeps less of a result (the Mind 6,000 characters, the bridge 24,000 bytes),
//! so the text went missing while the page said "continue with from=20000". The bridge says how many bytes it can carry; the part
//! fits that, counted in bytes (a Hindi letter is three), and the `from` it names is where the text the mind really got ended.
//! Pure: no fetch, no clock.

use super::page_marks::{Marker, MARK_BYTES};

/// The most characters of a page one part holds, whatever the way can carry.
pub const PART_CHARS: usize = 20_000;
/// The most characters of the page's address the first line says.
const ADDRESS_CHARS: usize = 300;
/// Room kept for the note that says where the part goes on, in bytes: two numbers of any size and the words.
const NOTE_ROOM: usize = 160;
/// Under this a limit is raised, so that every part moves on: a mind that can carry less than a line cannot read a page.
const LEAST_BYTES: usize = 600;
/// What every text from the web says first (the same words as `yantrik_web_search::render::FROM_THE_WEB`).
pub use yantrik_web_search::render::FROM_THE_WEB;

/// What a part says of itself when the page is cut (`network::PAGE_CUT`).
pub struct Page<'a> {
    pub address: &'a str,
    pub text: &'a str,
    /// The page goes on past what was fetched or laid out: said when the text ends.
    pub cut_note: Option<&'a str>,
}

/// At most [`PART_CHARS`] characters of the text from character `from`, in at most `most_bytes` bytes in all. Whatever is said of
/// the part (where it goes on, that the page ends or is cut) is in the first line, with the line every text from the web starts
/// with; everything below that line is the page, and only the page.
pub fn part(page: &Page<'_>, from: usize, most_bytes: usize) -> String {
    let total = page.text.chars().count();
    let mut address: String = page.address.chars().take(ADDRESS_CHARS).collect();
    if page.address.chars().count() > ADDRESS_CHARS {
        address.pop();
        address.push('…');
    }
    let first = |note: &str| {
        let note = if note.is_empty() { String::new() } else { format!("; {note}") };
        format!("Text of {address} ({FROM_THE_WEB}){note}")
    };
    if from > 0 && from >= total {
        return format!("{}.", first(&format!("no text from {from}: the page ends at {total}")));
    }
    // The body's bytes: what the way carries, less the first line, its colon and blank line, and the note's room.
    let room = most_bytes.max(LEAST_BYTES).saturating_sub(first("").len() + ":\n\n".len() + NOTE_ROOM);
    // What the bridge adds to the body after the cut (`page_marks`) is part of what the way carries.
    let (mut body, mut taken, mut marked, mut marker) = (String::new(), 0usize, 0usize, Marker::new());
    for c in page.text.chars().skip(from).take(PART_CHARS) {
        let mark = if marker.would_mark(c) { MARK_BYTES } else { 0 };
        if body.len() + marked + mark + c.len_utf8() > room && taken > 0 {
            break;
        }
        marker.feed(c);
        marked += mark;
        body.push(c);
        taken += 1;
    }
    let end = from + taken;
    let note = if end < total {
        format!("characters {from} to {end} of {total}; the page goes on: continue with from={end}")
    } else if let Some(cut) = page.cut_note {
        cut.to_string()
    } else if from > 0 {
        "the page ends here".to_string()
    } else {
        String::new()
    };
    format!("{}:\n\n{body}", first(&note))
}
