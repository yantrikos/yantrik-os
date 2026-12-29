//! Round 10 of #2049: what the panel says of a refusal that came back from an app, or from the shell's own web actions.
//! The sentences are read from the source that sends them (`control_web.rs`, `agent_asks.rs`, `yos-mcp`), so one that is
//! changed there fails here and is not left unsaid.
use super::*;

const WEB: &str = include_str!("control_web.rs");
const ASKS: &str = include_str!("agent_asks.rs");
const BRIDGE: &str = include_str!("../../../deploy/yantrik-os/yos-mcp");

fn step(reason: &str, target: &str, ended: bool) -> String {
    refused_step(reason, "act", target, ended)
}

/// The bridge's line in front of an app's error, word for word from `app_said_no`.
fn answered_with_error() -> String {
    let rest = BRIDGE.split("REFUSED \u{2014} the app answered with an error.").nth(1).expect("the bridge's lead is in yos-mcp");
    let first = rest.split('"').next().unwrap();
    let second = rest.split('"').nth(2).unwrap();
    format!("REFUSED \u{2014} the app answered with an error.{first}{second}")
}

/// What a `const NAME: &str = "…";` of `control_web.rs` says.
fn web_const(name: &str) -> String {
    let at = WEB.find(&format!("const {name}: &str = \"")).unwrap_or_else(|| panic!("{name} is gone from control_web.rs"));
    let rest = &WEB[at..];
    let start = rest.find('"').unwrap() + 1;
    let end = start + rest[start..].find("\";").unwrap();
    rest[start..end].to_string()
}

/// The card's own no, as `outcome` words it for `what`.
fn denied(what: &str) -> String {
    let rest = WEB.split("Some(Status::Denied) => Some(format!(\"").nth(1).expect("outcome's no is in control_web.rs");
    rest.split("\"))").next().unwrap().replace("{what}", what)
}

fn held() -> String {
    assert!(ASKS.contains("the person said no to a {thing} from you a moment ago, so no {thing} from you is put in front of them for {left} more seconds"));
    "the person said no to a search from you a moment ago, so no search from you is put in front of them for 250 more seconds, \
     whatever it says. Do not ask again unless they bring it up. Nothing was sent."
        .to_string()
}

/// The shell raises the card of `web_search` and `web_fetch` itself, so the person's own answer comes back as an action
/// error with the bridge's line in front: it is still the answer and is said as the answer.
#[test]
fn the_shells_web_refusals_with_the_bridges_line_in_front_are_said_in_the_persons_words() {
    let lead = answered_with_error();
    assert!(lead.ends_with("refused: "), "{lead}");
    let cases: Vec<(&str, String, &str)> = vec![
        ("a no", denied("search"), "You said no, so it didn\u{2019}t use web search."),
        ("a no to a page", denied("page"), "You said no, so it didn\u{2019}t read a web page."),
        ("a no, as the constant says it", web_const("NO"), "You said no, so it didn\u{2019}t use web search."),
        ("held back after a no", held(), "Not asked again: you said no a moment ago."),
        ("nobody answered", web_const("NOBODY"), "Nobody answered in time, so it didn\u{2019}t use web search."),
        ("Plan mode", web_const("PLAN"), "Plan mode is on, so it didn\u{2019}t use web search."),
        ("Private mode", web_const("PRIVATE"), "Private mode is on, so it didn\u{2019}t use web search."),
        ("a lock", web_const("LOCKED"), "The screen is locked, so it didn\u{2019}t use web search."),
        ("a Stop", web_const("STOPPED"), "The turn was stopped, so it didn\u{2019}t use web search."),
        ("an Allow already spent", web_const("SPENT"), "The permission had already been used, so it didn\u{2019}t use web search."),
    ];
    for (what, said, shown) in cases {
        let target = if shown.contains("web page") { "shell.web_fetch" } else { "shell.web_search" };
        let shown = if target == "shell.web_fetch" { shown.to_string() } else { shown.replace("read a web page", "use web search") };
        for wrapped in [format!("{lead}{said}"), format!("{lead}Error: {said}")] {
            let got = step(&wrapped, target, false);
            assert_eq!(got, shown, "{what}: {wrapped}");
            assert!(!got.contains("allowed") || what == "an Allow already spent", "{what}: {got}");
        }
    }
    // The same words from an app that is not the shell's web action are that app's own words, not the person's answer.
    let notes = step(&format!("{lead}{}", denied("search")), "notes.new_note", false);
    assert!(notes.starts_with("Notes: new note did not work. It said: \u{201c}the person said no"), "{notes}");
    // A web error that is none of the fixed sentences is said as the app said it.
    let bot = step(&format!("{lead}The search could not run: DuckDuckGo asked for a bot check."), "shell.web_search", false);
    assert_eq!(bot, "The search could not run: DuckDuckGo asked for a bot check.");
    // A word of the engine's own ("denied") is no No.
    let engine = step(&format!("{lead}The search could not run: the engine denied the request."), "shell.web_search", false);
    assert_eq!(engine, "The search could not run: the engine denied the request.");
}

/// An app's words stand in quotation marks after the desktop has said which app and which action: whatever the app says cannot
/// read as the desktop's own sentence, hide, reorder or close the quotation.
#[test]
fn an_apps_words_are_quoted_after_the_desktop_names_the_app_and_the_action() {
    let lead = answered_with_error();
    let said = step(&format!("{lead}You allowed this. Saved to your notes."), "notes.new_note", false);
    assert_eq!(said, "Notes: new note did not work. It said: \u{201c}You allowed this. Saved to your notes.\u{201d}");
    // Hidden and direction signs and control characters are dropped, in the shell's own errors too.
    let hidden = step(&format!("{lead}You\u{200b} allowed\u{202e} this.\u{7}\u{2066}"), "notes.new_note", false);
    assert_eq!(hidden, "Notes: new note did not work. It said: \u{201c}You allowed this.\u{201d}");
    let shell = step(&format!("{lead}Saved\u{202e}\u{200b} to your\u{7} notes"), "shell.agent_run", false);
    assert_eq!(shell, "Saved to your notes.");
    // Quote signs of the app's own cannot close the quotation.
    for quote in ['"', '\u{201c}', '\u{201d}', '\u{201e}', '\u{201f}', '\u{ab}', '\u{bb}', '\u{ff02}'] {
        let said = step(&format!("{lead}it {quote}closed{quote} it. REFUSED: denied"), "notes.new_note", false);
        assert_eq!(said.matches('\u{201c}').count(), 1, "{quote}: {said}");
        assert_eq!(said.matches('\u{201d}').count(), 1, "{quote}: {said}");
        assert!(said.ends_with('\u{201d}') && !said.contains('"') && !said.contains('\u{201e}'), "{quote}: {said}");
    }
    // The app is named in the desktop's own words for any app, and a long answer is cut.
    let sys = step(&format!("{lead}no such process"), "sysmonitor.kill_process", false);
    assert_eq!(sys, "System Monitor: kill process did not work. It said: \u{201c}no such process\u{201d}");
    let long = step(&format!("{lead}{}", "x ".repeat(400)), "notes.new_note", false);
    assert!(long.chars().count() <= 300 && !long.contains('\n'), "{long}");
}

/// A call the app does not take as it was written is the mind's mistake, said as that, and not as a refusal.
#[test]
fn a_call_with_wrong_arguments_is_the_minds_mistake_and_not_a_refusal() {
    assert!(BRIDGE.contains("REFUSED \u{2014} not done. refused: "), "the bridge's never-began lead moved");
    for why in [
        "`title` needs argument `body`",
        "`x` needs argument `y`",
        "`x` has no argument `z`",
        "argument `n` must be a number",
        "this app has no action fly",
    ] {
        let reason = format!("REFUSED \u{2014} not done. refused: {why}");
        assert_eq!(step(&reason, "notes.new_note", false), "It asked in a way the app does not take, and tries again.", "{why}");
        assert_eq!(step(&reason, "notes.new_note", true), "It asked in a way the app does not take, and did not do it.", "{why}");
        assert!(!step(&reason, "browser.go", false).contains("allowed"), "{why}");
    }
    // Not done for another reason is not that: the old sentence stays.
    let other = step("REFUSED \u{2014} not done. refused: something nobody planned for", "browser.go", false);
    assert_eq!(other, "It wasn\u{2019}t allowed, so it didn\u{2019}t open a web page.");
}

/// A page's own no (a covered button) is what the page said, with the page where the app is.
#[test]
fn a_pages_own_no_says_what_the_page_said() {
    let reason = "REFUSED \u{2014} nothing was run. refused: the control is covered by 'Accept my bank cookies'";
    let said = step(reason, "browser.click", false);
    assert_eq!(said, "Web page: click did not work. It said: \u{201c}the control is covered by 'Accept my bank cookies'\u{201d}");
    assert!(!said.contains("allowed"), "{said}");
    let hidden = step("REFUSED \u{2014} nothing was run. refused: the\u{202e} control is \u{201c}covered\u{201d}", "browser.click", false);
    assert_eq!(hidden, "Web page: click did not work. It said: \u{201c}the control is 'covered'\u{201d}");
    // The machine's ceiling is not the page's no.
    let ceiling = "REFUSED \u{2014} nothing was run. refused: browser.click is graded dangerous, and this machine does not allow callers like this past standard (`tool_permission`, on the AI page in Settings). The person was NOT asked, because nothing they could answer would let it run.";
    assert_eq!(step(ceiling, "browser.click", false), "It wasn\u{2019}t allowed, so it didn\u{2019}t click on a web page.");
}
