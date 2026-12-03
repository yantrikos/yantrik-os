//! The Lens's blocks: [`crate::markdown::ParsedBlock`]s turned into the `ContentBlock`s its bubble
//! draws. The kit's reply renderer decides what each block holds and how a list is numbered
//! (`yantrik_ui_kit::reply`); this copies them into the `ContentBlock` this program's Slint made, and
//! adds the tool card. The one place that does it, so a reply read live, read at the end of the
//! stream and put back from the store is drawn the same way.

use crate::markdown::ParsedBlock;
use crate::{ContentBlock, TableRow};
use slint::{ModelRc, VecModel};
use yantrik_ui_kit::reply::{number_markers, reply_blocks, ReplyBlock};

fn content_block(block: ReplyBlock) -> ContentBlock {
    ContentBlock {
        block_type: block.block_type.into(),
        text: block.text.into(),
        styled: block.styled,
        marker: block.marker.into(),
        depth: block.depth as i32,
        level: i32::from(block.level),
        lang: block.lang.into(),
        rows: ModelRc::new(VecModel::from(
            block
                .rows
                .into_iter()
                .map(|cells| TableRow { cells: ModelRc::new(VecModel::from(cells)) })
                .collect::<Vec<_>>(),
        )),
        ..Default::default()
    }
}

/// The blocks the bubble draws for parsed markdown: a list is one `item` block per entry (marker,
/// depth, its own text), a table one block holding its rows, a code block its language.
pub fn content_blocks(parsed: Vec<ParsedBlock>) -> Vec<ContentBlock> {
    let mut out = Vec::with_capacity(parsed.len());
    for block in parsed {
        // The card the bubble draws for a tool call; empty for every other block.
        let call = block.call.as_ref().map(crate::trail::ToolCall::to_card).unwrap_or_default();
        out.extend(reply_blocks(&block).into_iter().map(|b| ContentBlock { call: call.clone(), ..content_block(b) }));
    }
    number_lists(&mut out);
    out
}

/// Numbers the numbered items in order, and gives each bullet its glyph by depth: see
/// [`number_markers`], which holds the rule.
pub fn number_lists(blocks: &mut [ContentBlock]) {
    let markers = number_markers(
        blocks
            .iter()
            .map(|b| (b.block_type == "item").then_some((b.depth as usize, b.marker.as_str()))),
    );
    for (block, marker) in blocks.iter_mut().zip(markers) {
        if let Some(marker) = marker {
            block.marker = marker.into();
        }
    }
}
