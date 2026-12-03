//! The one renderer for a reply's words (#1499): markdown into blocks, and the blocks into what a
//! Slint view draws with `reply_blocks.slint`. The Lens and Y's bubble both use it, so an answer
//! reads the same wherever it is drawn.
//!
//! - [`parse`]: markdown into [`ParsedBlock`]s, line by line, with the half-streamed markers a
//!   reply has mid-stream left as text;
//! - [`blocks`]: parsed blocks into [`ReplyBlock`]s, the host-neutral form of the kit's
//!   `ContentBlock`; each program copies them into the `ContentBlock` its own Slint build made;
//! - [`links`]: what a link shows before it is pressed.

pub mod blocks;
pub mod lines;
pub mod links;
pub mod parse;

pub use blocks::{
    inline, is_ordered_item, number_items, number_markers, number_reply_blocks, opens_like_a_block,
    reply_blocks, ReplyBlock,
};
pub use parse::{parse_blocks, parse_blocks_with, strip_inline, styled, ParsedBlock};

#[cfg(test)]
mod tests;
