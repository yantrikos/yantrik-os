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

#[test]
fn a_tool_call_is_not_speech_even_in_pieces_or_when_it_never_ends() {
    assert_eq!(said(&["Let me look. <tool_call>{\"name\":\"files.read\",\"args\":{}}</tool_call> Done."]), ["Let me look.", "Done."]);
    assert_eq!(said(&["Ok. <tool", "_call>{\"name\":\"x\"}</tool_", "call>All set."]), ["Ok.", "All set."]);
    assert_eq!(said(&["Ok. <tool_call>{\"name\":\"x\", \"args\": {\"text\": \"it is 4821. Yes.\"}}\nMore words. And more."]), ["Ok."]);
}

#[test]
fn lines_that_are_json_a_list_a_tag_or_a_status_sign_are_not_speech() {
    let reply = "{\"name\": \"files.read\"}\n[1, 2, 3]\n<div>nothing here</div>\n\u{23f3} Working \u{2014} 3 min\n\u{26a0}\u{fe0f} Careful now\nThis is said.\n";
    assert_eq!(said(&[reply]), ["This is said."]);
    assert_eq!(said(&["\u{23f3} Work", "ing \u{2014} 3 min.\nDone."]), ["Done."]);
}

#[test]
fn the_tools_a_reply_names_are_handed_over_once() {
    let mut p = Prose::default();
    p.push("\u{2699}\u{fe0f} os_act calendar.list {\"args\":{}}\nYou are free.\n\u{2699} web_search...\n");
    assert_eq!(p.take_tools(), ["\u{2699}\u{fe0f} os_act calendar.list {\"args\":{}}", "\u{2699} web_search..."]);
    assert!(p.take_tools().is_empty());
}

#[test]
fn forty_thousand_letters_in_pieces_of_one_do_not_freeze_a_reply() {
    let start = std::time::Instant::now();
    let mut p = Prose::default();
    for i in 0..40_000 {
        p.push(if i % 8 == 7 { " " } else { "a" });
    }
    p.finish();
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_millis(50), "{took:?}");
}

#[test]
fn a_tool_call_in_the_text_is_handed_over_as_the_step_it_stands_for() {
    let mut p = Prose::default();
    p.push("Ok. <tool_call>{\"name\":\"get_weather\",\"arguments\":{\"city\":\"Pune\"}}</tool_call> ");
    p.push("<tool_call>{\"name\": \"os_act\", \"arguments\": {\"app\": \"email\", \"action\": \"search\"}}</tool_call>");
    p.push("<tool_call>{\"name\":\"read_file\",\"arg");
    p.finish();
    assert_eq!(p.take_tools(), ["\u{2699} get_weather", "\u{2699} os_act email.search", "\u{2699} read_file"]);
}
