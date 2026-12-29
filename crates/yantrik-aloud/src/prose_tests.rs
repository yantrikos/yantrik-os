use crate::prose::Prose;

fn said(pieces: &[&str]) -> Vec<String> {
    let mut p = Prose::default();
    let mut out: Vec<String> = pieces.iter().flat_map(|c| p.push(c)).collect();
    out.extend(p.finish());
    out
}

#[test]
fn code_and_tables_and_steps_and_thinking_are_not_for_a_person() {
    let reply = "<think>I should check the disk first.</think>Here is the fix.\n\
        ```rust\nfn main() { println!(\"hi. there.\"); }\n```\n\
        | name | size |\n|------|------|\n| a | 1 |\n\
        ⚙️ os_act files.list {\"args\":{}}\n\
        \n    indented_code();\n\
        That is all.\n";
    assert_eq!(said(&[reply]), ["Here is the fix.", "That is all."]);
}

#[test]
fn a_fence_that_arrives_in_pieces_is_still_a_fence() {
    assert_eq!(said(&["Before.\n``", "`py\nprint('a. b.')\n", "``", "`\nAfter."]), ["Before.", "After."]);
}

#[test]
fn a_tag_in_two_pieces_hides_the_thinking() {
    assert_eq!(said(&["<thi", "nk>secret plan. more.</th", "ink>Ok. Done."]), ["Ok.", "Done."]);
}

#[test]
fn a_list_reads_one_point_at_a_time_without_its_marks() {
    let list = "Three things:\n- Buy milk\n- Call Anna\n1. Pay the bill\n## Next\nSleep.";
    assert_eq!(said(&[list]), ["Three things:", "Buy milk", "Call Anna", "Pay the bill", "Next", "Sleep."]);
}

#[test]
fn a_rule_and_a_receipt_are_left_out() {
    assert_eq!(said(&["Hello.\n---\nReceipt: 4 files moved\n✓ Done\nBye.\n"]), ["Hello.", "Bye."]);
}

#[test]
fn the_first_sentence_comes_out_before_its_line_ends() {
    let mut p = Prose::default();
    assert!(p.push("Sure. I am look").len() == 1);
}
