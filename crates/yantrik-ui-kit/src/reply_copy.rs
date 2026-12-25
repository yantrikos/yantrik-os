//! A finished reply can be copied whole (#1113). Slint's `StyledText`, which draws a reply's words, has no selection,
//! so what a person can take is the whole reply, by a button that writes the clipboard on the press and never reads it.

use std::path::Path;

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

const BLOCKS: &str = "crates/yantrik-ui-slint/ui/components/reply_blocks.slint";
const MESSAGE: &str = "crates/yantrik-ui-slint/ui/components/chat_message.slint";

fn block<'a>(src: &'a str, start: &str) -> &'a str {
    let from = src.find(start).unwrap_or_else(|| panic!("`{start}` is gone")) + start.len();
    let mut depth = 1;
    for (i, c) in src[from..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[from..from + i];
                }
            }
            _ => {}
        }
    }
    panic!("`{start}` is not closed")
}

#[test]
fn the_copy_button_copies_the_replys_words_on_the_press_and_reads_nothing() {
    let blocks = read(BLOCKS);
    let copy = block(&blocks, "export component ReplyCopy inherits Rectangle {");
    assert!(copy.contains("ReplyActions.copy-text(root.text, root.press-id)"), "one call: the reply's words, by the code block's path");
    assert_eq!(copy.matches("copy-text(").count(), 1, "the one place it writes");
    let press = block(copy, "clicked => {");
    assert!(press.contains("copy-text("), "written inside the press and nowhere else");
    for forbidden in ["paste", "clipboard", "read-text", "cut("] {
        assert!(!copy.to_lowercase().contains(forbidden), "{forbidden}: nothing reads the clipboard");
    }
}

#[test]
fn only_a_reply_that_has_ended_and_is_not_the_desktops_own_line_has_one() {
    let message = read(MESSAGE);
    assert!(message.contains("ReplyCopy,") || message.contains("ReplyCopy }"), "it is imported");
    let at = message.find(": ReplyCopy {").expect("the reply has a Copy");
    let line_start = message[..at].rfind("if ").expect("under a condition");
    let condition = &message[line_start..at];
    for needed in ["!root.data.is-streaming", "!root.is-desktop", "root.data.content != \"\""] {
        assert!(condition.contains(needed), "{needed}: {condition}");
    }
    assert_eq!(message.matches(": ReplyCopy {").count(), 1, "once per reply, not once per block");
    assert!(message[at..].contains("text: root.data.content;"), "the reply's own words");
}
