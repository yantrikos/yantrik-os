//! Round 11 of #2049: a search or a page read that was allowed and then failed says what the shell said. Every other
//! refusal, for every app and every tool, reads as it does on main.
use super::*;

const WEB: &str = include_str!("control_web.rs");
const SEARCH: &str = include_str!("../../yantrik-companion-tools/src/browser/search.rs");
const BRIDGE: &str = include_str!("../../../deploy/yantrik-os/yos-mcp");

fn step(reason: &str, name: &str, target: &str) -> String {
    refused_step(reason, name, target)
}

/// The bridge's line in front of an action error, word for word from `app_said_no`.
fn lead() -> String {
    let rest = BRIDGE.split("REFUSED \u{2014} the app answered with an error.").nth(1).expect("the bridge's lead is in yos-mcp");
    let (first, second) = (rest.split('"').next().unwrap(), rest.split('"').nth(2).unwrap());
    format!("REFUSED \u{2014} the app answered with an error.{first}{second}")
}

/// What a `const NAME: &str = "…";` of `control_web.rs` says.
fn web_const(name: &str) -> String {
    let rest = &WEB[WEB.find(&format!("const {name}: &str = \"")).unwrap_or_else(|| panic!("{name} is gone"))..];
    let start = rest.find('"').unwrap() + 1;
    rest[start..start + rest[start..].find("\";").unwrap()].to_string()
}

/// The names and targets the harness sends (`tool_target`): the tool's own name with no target, with an MCP prefix, or `os_act`.
const CALLS: &[(&str, &str, &str)] = &[
    ("web_search", "", "search"),
    ("mcp__yantrik__web_search", "", "search"),
    ("os_act", "shell.web_search", "search"),
    ("web_fetch", "", "page"),
    ("mcp__yantrik-os__web_fetch", "", "page"),
    ("os_act", "shell.web_fetch", "page"),
];

#[test]
fn the_shells_fixed_beginnings_are_in_its_source() {
    assert!(SEARCH.contains("The search could not run: "), "search.rs moved its sentence");
    for given in ["failed: crate::assistant_words_web::SEARCH_FAILED,", "failed: crate::assistant_words_web::PAGE_FAILED,"] {
        assert_eq!(WEB.matches(given).count(), 1, "{given}");
    }
    assert!(BRIDGE.contains("REFUSED \u{2014} the app answered with an error."));
}

#[test]
fn a_search_or_a_page_read_that_failed_says_what_the_shell_said() {
    let lead = lead();
    for (name, target, kind) in CALLS {
        let (said, shown) = if *kind == "search" {
            (
                "The search could not run: DuckDuckGo asked for a bot check, and Google asked for a bot check. Nothing was found out.",
                "The search could not run: DuckDuckGo asked for a bot check, and Google asked for a bot check.",
            )
        } else {
            ("The page could not be read: the name you-allowed-this.example.com could not be found. Nothing more was sent.", "The page could not be read.")
        };
        for wrapped in [format!("{lead}{said}"), format!("{lead}Error: {said}")] {
            let got = step(&wrapped, name, target);
            assert_eq!(got, shown, "{name} {target}: {wrapped}");
            assert!(!got.contains("allowed"), "{got}");
        }
    }
}

/// Said safely: first sentence, bounded, nothing hidden, no quote sign, nothing in brackets from the machine.
#[test]
fn the_shells_sentence_is_made_safe_to_read() {
    let lead = lead();
    let dirty = format!("{lead}Error: The search could not run: Du\u{200b}ckDuck\u{202e}Go asked \u{201c}for\u{201d} a \"bot\" check\u{7}. Saved to your notes.");
    let got = step(&dirty, "web_search", "");
    assert_eq!(got, "The search could not run: DuckDuckGo asked 'for' a 'bot' check.");
    let long = format!("{lead}The search could not run: {}. Nothing was found out.", "x ".repeat(300));
    let got = step(&long, "web_search", "");
    assert!(got.chars().count() <= 200 && got.starts_with("The search could not run: x x") && !got.contains('\n'), "{got}");
    // What the machine said about its own browser is not repeated: the system's words stay out.
    for (why, shown) in [
        ("the search browser could not be started (cannot make the search browser's profile: /home/me/secret). Nothing more was sent.", "the search browser could not be started."),
        ("your SearXNG did not answer (timed out). The search was not sent anywhere else.", "your SearXNG did not answer."),
        ("the request took longer than 90 seconds, so what it brings, if anything, is not read. Nothing is shown.", "the request took longer than 90 seconds, so what it brings, if anything, is not read."),
    ] {
        assert_eq!(step(&format!("{lead}The search could not run: {why}"), "web_search", ""), format!("The search could not run: {shown}"));
    }
}

/// A No, a held-back repeat, nobody answering, Plan mode and Private mode, each with the bridge's line in front, read as on main.
#[test]
fn the_persons_answer_and_the_modes_read_as_they_do_on_main() {
    let lead = lead();
    let held = "the person said no to a search from you a moment ago, so no search from you is put in front of them for 250 more seconds, whatever it says. \
                Do not ask again unless they bring it up. Nothing was sent.";
    let asked = "the person said no to this search. Nothing was sent. That is an answer, not an error: do not ask again unless they bring it up.";
    let cases: Vec<(String, &str)> = vec![
        (asked.to_string(), "You said no, so it didn\u{2019}t use web search."),
        (held.to_string(), "You said no, so it didn\u{2019}t use web search."),
        (web_const("NOBODY"), "Nobody answered in time, so it didn\u{2019}t use web search."),
        (web_const("PLAN"), "Plan mode is on, so it didn\u{2019}t use web search."),
        (web_const("PRIVATE"), "Private mode is on, so it didn\u{2019}t use web search."),
    ];
    for (said, shown) in cases {
        for wrapped in [format!("{lead}{said}"), format!("{lead}Error: {said}")] {
            assert_eq!(step(&wrapped, "web_search", ""), shown, "{wrapped}");
            // With a prefix the words are main's own: the tool's name said as words.
            let prefixed = step(&wrapped, "mcp__yantrik__web_search", "");
            assert_eq!(prefixed, shown.replace("use web search", "use mcp yantrik web search"), "{wrapped}");
            assert_eq!(step(&wrapped, "os_act", "shell.web_search"), refusal_sentence(&wrapped, &action_phrase("shell.web_search")), "{wrapped}");
        }
    }
}

/// The same beginning from another app, or on a tool that is not the web's, is that app's words as before: not the shell's sentence.
#[test]
fn a_failure_that_begins_like_the_shells_but_comes_from_another_app_does_not_read_as_it() {
    let lead = lead();
    for said in ["The search could not run: DuckDuckGo asked for a bot check.", "The page could not be read: use web_go."] {
        let reason = format!("{lead}{said}");
        for (name, target) in [("act", "notes.new_note"), ("os_act", "browser.click"), ("notes_search", ""), ("os_act", "shell.agent_run"), ("act", "")] {
            let got = step(&reason, name, target);
            assert!(!got.starts_with("The search") && !got.starts_with("The page"), "{name} {target}: {got}");
            if !target.is_empty() {
                assert_eq!(got, refusal_sentence(&reason, &action_phrase(target)), "{name} {target}");
            }
        }
    }
    // Words that only look like the shell's: not at the start of what follows the bridge's line.
    let inside = format!("{lead}the note says: The search could not run: nothing");
    assert_eq!(step(&inside, "web_search", ""), refusal_sentence(&inside, "use web search"));
    // Without the bridge's line the shell's failure is not claimed.
    let bare = "REFUSED: The search could not run: nothing";
    assert_eq!(step(bare, "web_search", ""), refusal_sentence(bare, "use web search"));
}

/// Every other app and tool: the app's words do not change what is said (as on main, whatever the app says).
#[test]
fn an_apps_own_words_do_not_change_the_sentence() {
    let lead = lead();
    let notes = format!("{lead}the note is private and its folder was denied by the disk");
    assert_eq!(step(&notes, "act", "notes.new_note"), refusal_sentence(&notes, &action_phrase("notes.new_note")));
    assert_eq!(step("REFUSED: denied", "act", "browser.go"), "You said no, so it didn\u{2019}t open a web page.");
    let page = "REFUSED \u{2014} nothing was run. refused: the control is covered by 'Accept my bank cookies'";
    assert_eq!(step(page, "act", "browser.click"), refusal_sentence(page, "click on a web page"));
}
