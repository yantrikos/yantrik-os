//! The moved parser and blocks, on what Y's bubble is given: no tool trail, only words.

use super::*;

fn kinds<C>(blocks: &[ParsedBlock<C>]) -> Vec<&'static str> {
    blocks.iter().map(|b| b.block_type).collect()
}

fn styles(text: &slint::StyledText) -> String {
    format!("{text:?}")
}

/// Every block of a reply, in order, its lists numbered.
fn reply_blocks_of<C>(parsed: &[ParsedBlock<C>]) -> Vec<ReplyBlock> {
    let mut out: Vec<ReplyBlock> = parsed.iter().flat_map(reply_blocks).collect();
    number_reply_blocks(&mut out);
    out
}

const ANSWER: &str = "# Plan\n\nIt is **very** slow and `cargo` runs it.\n\n- one\n- two **bold**\n1. first\n2. second\n\n| Name | Size |\n|------|------|\n| a.txt | 4 KB |\n\n```\nlet x = 1;\n```";

#[test]
fn an_answer_parses_into_its_blocks_with_no_tool_reader() {
    let blocks = parse_blocks(ANSWER);
    assert_eq!(
        kinds(&blocks),
        vec!["heading", "text", "bullet", "table", "code"]
    );
    assert_eq!((blocks[0].level, blocks[0].text.as_str()), (1, "Plan"));
    assert_eq!(blocks[1].text, "It is very slow and cargo runs it.");
    assert_eq!(
        blocks[3].rows,
        vec![vec!["Name", "Size"], vec!["a.txt", "4 KB"]]
    );
}

#[test]
fn a_tool_reader_makes_tool_blocks_and_may_take_the_next_line() {
    let blocks = parse_blocks_with("Hi.\n⚙️ call a\nargs a\nDone.", |line, next| {
        line.starts_with('⚙').then(|| {
            (
                line.len(),
                next.is_some_and(|n| n.starts_with("args")),
                "a call".to_string(),
            )
        })
    });
    assert_eq!(kinds(&blocks), vec!["text", "tool", "text"]);
    assert_eq!(blocks[1].text, "a call");
    assert!(blocks[1].call.is_some() && blocks[0].call.is_none());
    assert_eq!(
        blocks[2].text, "Done.",
        "the line the reader took is not prose"
    );
}

#[test]
fn blocks_carry_headings_markers_and_styled_text_and_no_raw_marks() {
    let blocks = reply_blocks_of(&parse_blocks(ANSWER));
    let types: Vec<&str> = blocks.iter().map(|b| b.block_type.as_str()).collect();
    assert_eq!(
        types,
        vec!["heading", "text", "item", "item", "item", "item", "table", "code"]
    );
    let markers: Vec<&str> = blocks
        .iter()
        .filter(|b| b.block_type == "item")
        .map(|b| b.marker.as_str())
        .collect();
    assert_eq!(markers, vec!["\u{2022}", "\u{2022}", "1.", "2."]);
    assert!(
        styles(&blocks[1].styled).contains("Strong") && styles(&blocks[1].styled).contains("Code")
    );
    assert_eq!(blocks[6].rows.len(), 2);
    for b in &blocks {
        assert!(
            !b.text.contains("**") && !b.text.contains("|--"),
            "{:?}",
            b.text
        );
    }
}

#[test]
fn a_half_streamed_marker_is_text_until_it_closes_and_never_panics() {
    let mut seen = String::new();
    for piece in [
        "It is **ve",
        "ry** sl",
        "ow\n\n- a\n- b `co",
        "de`\n\n| a | b",
        " |\n|---|---|\n| 1 |",
    ] {
        seen.push_str(piece);
        let blocks = reply_blocks_of(&parse_blocks(&seen));
        assert!(!blocks.is_empty());
    }
    let open = &reply_blocks_of(&parse_blocks("It is **ve"))[0];
    assert_eq!(
        open.styled,
        slint::StyledText::from_plain_text("It is **ve")
    );
    let closed = &reply_blocks_of(&parse_blocks("It is **very**"))[0];
    assert!(styles(&closed.styled).contains("Strong"));
}

#[test]
fn numbers_carry_on_across_a_break_and_bullets_take_a_glyph_by_depth() {
    let item = |depth, marker| Some((depth, marker));
    let out = number_markers([
        item(0, "1."),
        item(0, "7."),
        None,
        item(0, "5."),
        item(1, ""),
        item(2, ""),
        item(0, ""),
    ]);
    let out: Vec<_> = out.into_iter().map(|m| m.unwrap_or_default()).collect();
    assert_eq!(
        out,
        vec!["1.", "2.", "", "5.", "\u{25E6}", "\u{25AA}", "\u{2022}"]
    );
}

#[test]
fn a_link_shows_where_it_goes() {
    let shown = links::show_link_targets("[Guide](https://docs.example.com/x)");
    assert!(shown.contains("(docs.example.com)"), "{shown}");
}

#[test]
fn a_table_cell_that_opens_like_an_ordered_item_is_the_characters_it_is() {
    for cell in ["1. Intro", "12) Setup", "3.\tTab"] {
        assert!(is_ordered_item(cell), "{cell:?}");
        let md = format!("| {cell} | b |\n|---|---|\n| {cell} | y |");
        let blocks = reply_blocks_of(&parse_blocks(&md));
        let table = blocks
            .iter()
            .find(|b| b.block_type == "table")
            .expect("a table");
        assert_eq!(
            table.rows[1][0],
            slint::StyledText::from_plain_text(cell),
            "{cell:?} is not a list entry"
        );
    }
    for cell in ["1.5 GB", "2024", "a 1. b", "-x"] {
        assert!(!is_ordered_item(cell), "{cell:?}");
    }
}

#[test]
fn a_bare_ordinal_opens_an_empty_entry_so_it_is_kept_as_characters() {
    for cell in ["1.", "12)"] {
        assert!(is_ordered_item(cell), "{cell:?}");
        assert!(opens_like_a_block(cell), "{cell:?}");
    }
    for cell in ["**Step 1**", "*note*", "plain", "-x"] {
        assert!(!opens_like_a_block(cell), "{cell:?}");
    }
    for cell in ["-", "+ x", "* x", "# h", "> q"] {
        assert!(opens_like_a_block(cell), "{cell:?}");
    }
}

#[test]
fn number_items_numbers_a_run_in_place() {
    let mut blocks = reply_blocks_of(&parse_blocks("1. a\n2. b\n\n- c"));
    number_reply_blocks(&mut blocks);
    let markers: Vec<&str> = blocks.iter().map(|b| b.marker.as_str()).collect();
    assert_eq!(markers, vec!["1.", "2.", "\u{2022}"]);
}
