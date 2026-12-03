//! The bubble's answer (#1499), drawn the way the Lens draws a reply: the kit's markdown parser and
//! blocks (`yantrik_ui_kit::reply`), shown by `ui/answer.slint` with the kit's `Reply*` components.
//! This file turns the answer's words into the blocks the view takes, and decides how tall the
//! bubble's surface should be: it grows with the answer up to a limit, then the answer scrolls.

use slint::{ModelRc, VecModel};
use yantrik_ui_kit::reply::{self, ParsedBlock, ReplyBlock};

use crate::{BubbleView, ContentBlock, TableRow};

/// The answer's area stops growing at this share of the output's height.
const MOST_OF_OUTPUT: f32 = 0.6;

/// A table at 300 px is not a grid: each row is a line, "first cell — the rest". The header row is
/// bold. A first cell that opens like a list item or a heading keeps its characters.
fn table_lines<C>(block: &ParsedBlock<C>) -> Vec<ReplyBlock> {
    block
        .rows
        .iter()
        .enumerate()
        .filter_map(|(n, row)| {
            let mut cells = row.iter().map(String::as_str).filter(|c| !c.is_empty());
            let first = cells.next()?;
            let rest: Vec<&str> = cells.collect();
            let mut line = if first.starts_with(['#', '>', '-', '+', '*']) {
                format!("\\{first}")
            } else {
                first.to_string()
            };
            if !rest.is_empty() {
                line.push_str(" \u{2014} ");
                line.push_str(&rest.join(" \u{b7} "));
            }
            let (text, markdown) = if n == 0 {
                let plain = reply::strip_inline(&line);
                (plain.clone(), format!("**{plain}**"))
            } else {
                (reply::strip_inline(&line), line)
            };
            Some(ReplyBlock {
                block_type: "text".into(),
                text,
                styled: reply::inline(&markdown),
                ..Default::default()
            })
        })
        .collect()
}

/// The blocks of an answer, as they stand now: a half-streamed marker is text until it closes, and
/// the same words give the same blocks, so a piece arriving redraws without moving anything.
pub fn blocks_of(answer: &str) -> Vec<ReplyBlock> {
    let parsed = reply::parse_blocks(answer);
    let mut out: Vec<ReplyBlock> = Vec::new();
    for block in &parsed {
        if block.block_type == "table" {
            out.extend(table_lines(block));
        } else {
            out.extend(reply::reply_blocks(block));
        }
    }
    let markers = reply::number_markers(
        out.iter()
            .map(|b| (b.block_type == "item").then_some((b.depth, b.marker.as_str()))),
    );
    for (block, marker) in out.iter_mut().zip(markers) {
        if let Some(marker) = marker {
            block.marker = marker;
        }
    }
    out
}

fn content_block(b: ReplyBlock) -> ContentBlock {
    ContentBlock {
        block_type: b.block_type.into(),
        text: b.text.into(),
        styled: b.styled,
        marker: b.marker.into(),
        depth: b.depth as i32,
        level: i32::from(b.level),
        lang: b.lang.into(),
        rows: ModelRc::new(VecModel::from(
            b.rows
                .into_iter()
                .map(|cells| TableRow {
                    cells: ModelRc::new(VecModel::from(cells)),
                })
                .collect::<Vec<_>>(),
        )),
        ..Default::default()
    }
}

/// Put the answer on the view as blocks. The view's scroll is not touched.
pub fn show(view: &BubbleView, answer: &str) {
    let blocks: Vec<ContentBlock> = blocks_of(answer).into_iter().map(content_block).collect();
    view.set_answer(ModelRc::new(VecModel::from(blocks)));
}

/// Where the bubble's surface sits and how tall it is wanted.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// The output's size.
    pub output: (u32, u32),
    /// Output-relative top and left margins of the surface.
    pub top: i32,
    pub left: i32,
    /// The surface's height now (the width is [`crate::BUBBLE`]'s).
    pub height: u32,
}

impl Fit {
    pub fn new(output: (u32, u32), (left, top): (i32, i32)) -> Self {
        Fit {
            output,
            top,
            left,
            height: crate::BUBBLE.1,
        }
    }

    /// The height the surface should be for an answer that would like `want` px, in a bubble whose
    /// other parts take `chrome`: never under the opening size, the answer's area at most 60% of the
    /// output, and the whole never taller than the output.
    pub fn height_for(&self, want: f32, chrome: f32) -> u32 {
        let most = (self.output.1 as f32 * MOST_OF_OUTPUT).max(0.0);
        let total = chrome.max(0.0) + want.max(0.0).min(most);
        (total.ceil() as u32).clamp(crate::BUBBLE.1.min(self.output.1), self.output.1.max(1))
    }

    /// The top margin for a surface of `height`: moved up when it would run off the output's bottom.
    pub fn top_for(&self, height: u32) -> i32 {
        self.top.min(self.output.1 as i32 - height as i32).max(0)
    }
}

/// Set the answer and, when the answer wants another height, ask the compositor for it. `true`
/// when it did: the compositor's configure then redraws, so the caller does not draw this time.
pub fn apply(view: &BubbleView, fit: &mut Fit, panel: &crate::Panel, answer: &str) -> bool {
    show(view, answer);
    let height = fit.height_for(view.get_answer_want(), view.get_chrome());
    if height == fit.height {
        return false;
    }
    fit.height = height;
    let top = fit.top_for(height);
    panel.resize(crate::BUBBLE.0, height, top, fit.left);
    true
}
