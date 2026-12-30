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
fn forty_thousand_letters_in_pieces_of_one_do_not_freeze_a_reply() {
    let start = std::time::Instant::now();
    let mut p = Prose::default();
    for i in 0..40_000 {
        p.push(if i % 8 == 7 { " " } else { "a" });
    }
    p.finish();
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");
}

#[test]
fn a_call_printed_over_several_lines_is_skipped_until_it_closes() {
    assert_eq!(said(&["Ok.\n{\n  \"name\": \"x\",\n  \"text\": \"Hello there. It is a } day.\"\n}\nDone."]), ["Ok.", "Done."]);
    assert_eq!(said(&["Ok.\n[\n  1,\n  2\n]\nDone."]), ["Ok.", "Done."]);
    assert_eq!(said(&["Ok.\n<function=get_weather>\n<parameter=city>Pune. Rain</parameter>\n</function>\nDone."]), ["Ok.", "Done."]);
    assert_eq!(said(&["Ok.\n<tool_call>\n{\"name\": \"x\"}\n</tool_call>\nDone."]), ["Ok.", "Done."]);
    // Letter by letter, the same.
    let text = "Ok.\n{\n  \"name\": \"x\"\n}\n<function=a>\nb\n</function>\nDone.";
    let letters: Vec<String> = text.chars().map(String::from).collect();
    let pieces: Vec<&str> = letters.iter().map(String::as_str).collect();
    assert_eq!(said(&pieces), ["Ok.", "Done."]);
}

#[test]
fn a_call_that_never_closes_ends_the_speech_of_that_answer() {
    assert_eq!(said(&["Ok.\n{\n  \"name\": \"x\",\nIt goes on. And on.\nMore here."]), ["Ok."]);
    assert_eq!(said(&["Ok.\n<function=get_weather>\nIt goes on. And on.\nMore here."]), ["Ok."]);
    assert_eq!(said(&["Ok.\n<tool_call>\nIt goes on. And on.\nMore here."]), ["Ok."]);
}

/// A run of one sign, forty thousand long, as the pieces of one character arrive: under a second in a debug build.
fn no_freeze(sign: &str) {
    let start = std::time::Instant::now();
    let mut p = Prose::default();
    let mut n = 0;
    for _ in 0..40_000 {
        n += p.push(sign).len();
    }
    n += p.finish().len();
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(1), "{sign:?}: {took:?}");
    let _ = n;
}

#[test]
fn a_run_of_one_sign_does_not_freeze_a_reply() {
    for sign in [" ", "\t", ".", "\"", "[", "]", "(", ")", ",", "\u{3002}", "a", "<", "{", "-", "`", "!", "\u{300d}"] {
        no_freeze(sign);
    }
}

#[test]
fn a_run_of_one_sign_in_one_piece_does_not_freeze_a_reply() {
    for sign in [" ", "\t", ".", "\"", "[", ",", "\u{3002}", "a"] {
        let start = std::time::Instant::now();
        let mut p = Prose::default();
        let pieces = p.push(&sign.repeat(40_000)).len() + p.finish().len();
        assert!(start.elapsed() < std::time::Duration::from_secs(1), "{sign:?}: {:?}", start.elapsed());
        let _ = pieces;
    }
}

#[test]
fn a_piece_is_never_longer_than_three_hundred_characters() {
    let mut p = Prose::default();
    let mut all = p.push(&"a".repeat(1000));
    all.extend(p.finish());
    assert!(all.len() >= 3 && all.iter().all(|s| s.chars().count() <= 300), "{:?}", all.iter().map(|s| s.len()).collect::<Vec<_>>());
    let mut p = Prose::default();
    let mut all = p.push(&"word ".repeat(200));
    all.extend(p.finish());
    assert!(all.iter().all(|s| s.chars().count() <= 300 && !s.starts_with(' ') && s.ends_with("word")), "cut at a space: {all:?}");
}

fn prose_of(text: &str, piece: usize) -> Vec<String> {
    let mut p = crate::prose::Prose::default();
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = chars.chunks(piece).flat_map(|c| p.push(&c.iter().collect::<String>())).collect();
    out.extend(p.finish());
    out
}

#[test]
fn a_call_with_its_arguments_on_the_next_lines_is_skipped_until_it_closes() {
    for piece in [1, 3, 1000] {
        assert_eq!(
            prose_of("Let me look.\nweb_search({\n  \"query\": \"rain in Pune. Really.\"\n})\nIt will rain.", piece),
            ["Let me look.", "It will rain."],
            "{piece}"
        );
        assert_eq!(
            prose_of("Thinking about it.\nAction Input: {\n\"q\": \"rain in Pune\"\n}\nIt will rain.", piece),
            ["Thinking about it.", "It will rain."],
            "{piece}"
        );
        assert_eq!(prose_of("web_search({\"q\": \"rain\"})\nIt will rain.", piece), ["It will rain."], "{piece}");
        assert_eq!(
            prose_of("Checking.\n<invoke name=\"web_search\">\n<parameter name=\"query\">\nrain in Pune today\nand tomorrow\n</parameter>\n</invoke>\nIt will rain.", piece),
            ["Checking.", "It will rain."],
            "{piece}"
        );
    }
}

#[test]
fn a_word_that_only_looks_like_a_call_is_spoken() {
    assert_eq!(prose_of("web_search is a tool.\nf(x) is a function.\nSure (really).", 1000), ["web_search is a tool.", "f(x) is a function.", "Sure (really)."]);
}

#[test]
fn a_call_with_its_arguments_in_a_bracket_on_one_line_is_not_read() {
    let mut p = crate::prose::Prose::default();
    let mut said = p.push("web_search(query=\"weather in Pune\")\nIt is sunny.\nshell.run(\"ls\")\nAnd warm.\nf(x) is a function.\n");
    said.extend(p.finish());
    assert_eq!(said, ["It is sunny.", "And warm.", "f(x) is a function."]);
}

#[test]
fn a_point_that_begins_in_bold_is_read_and_a_rule_is_not() {
    for (answer, said) in [
        ("- **Milk** is low.", vec!["Milk is low."]),
        ("* **Milk** is low.\n- __Bread__ is there.", vec!["Milk is low.", "Bread is there."]),
        ("***Milk*** is low.", vec!["Milk is low."]),
        ("1. **Milk** is low.", vec!["Milk is low."]),
        ("One.\n---\nTwo.\n* * *\nThree.\n=====\n", vec!["One.", "Two.", "Three."]),
    ] {
        assert_eq!(crate::table_tests::always("hi", answer), said, "{answer}");
    }
}
