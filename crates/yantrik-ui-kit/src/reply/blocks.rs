//! A reply's parsed blocks as the blocks a view draws. The one place that does it, so a reply read
//! live, read at the end of the stream and put back from the store is drawn the same way.
//!
//! The kit's Slint `ContentBlock` is compiled into each program that imports it, so there is no one
//! Rust type for it here: [`ReplyBlock`] is its host-neutral twin, and a program copies each into
//! its own (a few field-for-field lines). What a block holds, and how a list is numbered, is decided
//! here and nowhere else.

use super::links::show_link_targets;
use super::parse::{strip_inline, styled, ParsedBlock};
use slint::StyledText;

/// One block of a reply, ready to draw: the fields of the kit's `ContentBlock`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplyBlock {
    /// "text", "item", "heading", "code", "quote", "rule", "table" or "tool".
    pub block_type: String,
    /// The block as plain text, inline markers stripped.
    pub text: String,
    /// The block with its bold, inline code, strikethrough and links, for one `StyledText`.
    pub styled: StyledText,
    /// An "item"'s marker: empty until [`number_markers`] gives it its number or glyph.
    pub marker: String,
    /// An "item"'s nesting, 0 to 4.
    pub depth: usize,
    /// A "heading"'s level, 1 to 6.
    pub level: u8,
    /// A "code" block's language.
    pub lang: String,
    /// A "table"'s rows of cells, the header row first.
    pub rows: Vec<Vec<StyledText>>,
}

/// A piece of inline markdown as `StyledText`; text `StyledText` refuses is drawn as it reads.
pub fn inline(markdown: &str) -> StyledText {
    StyledText::from_markdown(&show_link_targets(markdown))
        .unwrap_or_else(|_| StyledText::from_plain_text(&strip_inline(markdown)))
}

/// A table cell; the header row's are bold. A cell that is only a dash, or opens like a list item
/// or a heading, is the characters it is: read as markdown a lone `-` is an empty bullet.
fn table_cell(markdown: &str, header: bool) -> StyledText {
    let looks_like_block = opens_like_a_block(markdown);
    if looks_like_block {
        StyledText::from_plain_text(markdown)
    } else if header && !markdown.is_empty() {
        inline(&format!("**{markdown}**"))
    } else {
        inline(markdown)
    }
}

/// The blocks a view draws for one parsed block: a list is one `item` per entry (depth and its own
/// text; the marker comes from [`number_markers`]), a table one block holding its rows, a code
/// block its language. Anything else is one block.
pub fn reply_blocks<C>(block: &ParsedBlock<C>) -> Vec<ReplyBlock> {
    if block.block_type == "bullet" {
        return block
            .items
            .iter()
            .map(|item| ReplyBlock {
                block_type: "item".into(),
                text: strip_inline(&item.markdown),
                styled: inline(&item.markdown),
                marker: item.number.map_or_else(String::new, |n| format!("{n}.")),
                depth: item.depth.min(4),
                ..Default::default()
            })
            .collect();
    }
    vec![ReplyBlock {
        block_type: block.block_type.into(),
        text: block.text.clone(),
        styled: styled(block),
        lang: block.lang.clone(),
        level: block.level,
        rows: block
            .rows
            .iter()
            .enumerate()
            .map(|(n, row)| row.iter().map(|c| table_cell(c, n == 0)).collect())
            .collect(),
        ..Default::default()
    }]
}

/// Number the list items of a run of blocks in place: each `item` gets its number or its glyph by
/// depth (see [`number_markers`], which holds the rule). The one numbering loop. `item` reads a
/// block as `Some((depth, marker as written))` for a list item and `None` for any other, and `set`
/// writes the marker back, so a view's own `ContentBlock` (the kit's Slint is generated per crate)
/// is numbered by the same code as a [`ReplyBlock`].
pub fn number_items<B>(
    blocks: &mut [B],
    item: impl for<'a> Fn(&'a B) -> Option<(usize, &'a str)>,
    set: impl Fn(&mut B, String),
) {
    let markers = number_markers(blocks.iter().map(&item));
    for (block, marker) in blocks.iter_mut().zip(markers) {
        if let Some(marker) = marker {
            set(block, marker);
        }
    }
}

/// [`number_items`] for [`ReplyBlock`]s.
pub fn number_reply_blocks(blocks: &mut [ReplyBlock]) {
    number_items(
        blocks,
        |b| (b.block_type == "item").then_some((b.depth, b.marker.as_str())),
        |b, marker| b.marker = marker,
    );
}

/// Whether a table cell, read as markdown, would open a block (a heading, a quote, a bullet, an
/// ordered entry) and so is not the characters it is. A `-`, `+` or `*` opens one alone or with its
/// space (`**bold**` and `*note*` do not); `#` and `>` open one as they stand.
pub fn opens_like_a_block(text: &str) -> bool {
    text.starts_with(['#', '>'])
        || ["-", "+", "*"]
            .iter()
            .any(|m| text == *m || text.starts_with(&format!("{m} ")))
        || is_ordered_item(text)
}

/// Whether `text` opens like an ordered list item (`1. `, `12) `): read as markdown it would be a
/// list entry, not the characters it is. A bare `1.` or `1)` opens an empty one, as a lone `-` does.
pub fn is_ordered_item(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    digits > 0
        && text[digits..].starts_with(['.', ')'])
        && text[digits + 1..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}

/// The markers of a run of blocks: for each, `Some((depth, marker as written))` when it is a list
/// item and `None` when it is not; the answer is the marker each item is drawn with (`None` for a
/// block that is not one).
///
/// The numbered items count in order. A list the reply broke with a blank line, with an indented
/// paragraph, or across two of the turn's text items is still one list while only items lie
/// between its entries, so it counts on (`1.` `2.` `3.`) as CommonMark counts it, not from `1.`
/// again at each piece. Anything else between two items starts a list afresh from the number it
/// was written with. Bullets get their glyph by depth.
pub fn number_markers<'a>(
    items: impl IntoIterator<Item = Option<(usize, &'a str)>>,
) -> Vec<Option<String>> {
    let mut counts: Vec<Option<u64>> = Vec::new();
    items
        .into_iter()
        .map(|item| {
            let Some((depth, written)) = item else {
                counts.clear();
                return None;
            };
            counts.truncate(depth + 1);
            counts.resize(depth + 1, None);
            // An empty marker is a bullet; a marker written as `N.` is a number to carry on from.
            let written = written.trim_end_matches('.').parse::<u64>().ok();
            counts[depth] = match (written, counts[depth]) {
                (Some(_), Some(prev)) => Some(prev + 1),
                (written, _) => written,
            };
            Some(match counts[depth] {
                Some(n) => format!("{n}."),
                None => ["\u{2022}", "\u{25E6}", "\u{25AA}"][depth % 3].to_string(),
            })
        })
        .collect()
}
