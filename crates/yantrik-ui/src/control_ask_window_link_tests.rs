use super::*;
use std::cell::RefCell;

fn opened(url: &str) -> (Result<(), String>, Vec<String>) {
    let seen = RefCell::new(Vec::new());
    let result = open_with(url, |u| {
        seen.borrow_mut().push(u.to_string());
        Ok(())
    });
    (result, seen.into_inner())
}

#[test]
fn a_web_address_reaches_the_opener_as_the_lens_reads_it() {
    let (result, seen) = opened("https://example.com/a%20b");
    assert!(result.is_ok());
    assert_eq!(seen, vec!["https://example.com/a%20b"]);
    let (_, seen) = opened(" https://example.com/x\n");
    assert_eq!(seen, vec!["https://example.com/x"]);
}

#[test]
fn a_backslash_address_is_opened_as_the_browser_reads_it() {
    let (result, seen) = opened("https://evil.example\\@bank.example");
    assert!(result.is_ok());
    assert_eq!(
        seen,
        vec!["https://evil.example/@bank.example"],
        "the host that opens is the one the link showed"
    );
}

#[test]
fn what_the_lens_refuses_never_reaches_the_opener() {
    for refused in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,<b>x</b>",
        "ssh://host",
        "https://a b",
        "https://",
        "",
        "-https://x",
    ] {
        let (result, seen) = opened(refused);
        assert!(result.is_err(), "{refused:?}");
        assert!(seen.is_empty(), "{refused:?} reached the opener");
    }
}

#[test]
fn an_opener_that_fails_says_so() {
    assert_eq!(
        open_with("https://example.com", |_| Err::<(), _>("no browser".into())),
        Err("no browser".into())
    );
}

/// Run the act's order with a recording opener; `allowed` is the caller's judgment.
fn through_the_act(allowed: Result<(), String>, url: &str) -> (Result<(), String>, Vec<String>) {
    let seen = RefCell::new(Vec::new());
    let result = open_link_with(
        || allowed,
        url,
        |u| {
            seen.borrow_mut().push(u.to_string());
            Ok(())
        },
    );
    (result, seen.into_inner())
}

#[test]
fn a_refused_caller_leaves_the_opener_uncalled() {
    let (result, seen) = through_the_act(Err("nobody".into()), "https://example.com");
    assert_eq!(result, Err("nobody".into()));
    assert!(seen.is_empty(), "the opener ran for a refused caller");
    let (result, seen) = through_the_act(Ok(()), "https://example.com");
    assert!(result.is_ok());
    assert_eq!(seen, vec!["https://example.com/"]);
}

#[test]
fn no_refusal_says_the_address_back() {
    for refused in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://a b/secret",
        "ssh://host",
        "https://",
        "-https://x",
    ] {
        let (result, _) = through_the_act(Ok(()), refused);
        let said = result.unwrap_err();
        assert!(
            !said.contains(refused) && !said.contains("secret"),
            "{refused:?} came back in {said:?}"
        );
        let said = through_the_act(Err("no".into()), refused).0.unwrap_err();
        assert!(!said.contains(refused), "{refused:?} came back in {said:?}");
    }
    // The act's own caller refusals, as they read outside a control call.
    let said = open_link(&serde_json::json!({ "url": "javascript:alert(1)" })).unwrap_err();
    assert!(!said.contains("javascript"), "{said}");
}

#[test]
fn nobody_is_the_locator_but_the_locator_for_links_too() {
    // Outside a control call there is no caller, so the kernel cannot vouch for one: refused
    // before the address is even read, so no opener can run.
    let refused = open_link(&serde_json::json!({ "url": "https://example.com" })).unwrap_err();
    assert!(
        refused.contains("would not say which process") || refused.contains("agent"),
        "{refused}"
    );
}

fn code() -> &'static str {
    let src = include_str!("control_ask_window_link.rs");
    &src[..src.find("#[cfg(test)]").unwrap()]
}

#[test]
fn the_agent_is_refused_before_the_locator_is_asked() {
    let src = include_str!("control_ask_window.rs");
    let body = &src[src.find("pub(crate) fn caller_ok()").unwrap()..];
    let (agent, locator) = (
        body.find("agent_is_calling()").unwrap(),
        body.find("only_the_locator(").unwrap(),
    );
    assert!(agent < locator);
}

#[test]
fn the_act_judges_first_opens_through_the_lens_opener_and_off_the_ui_thread() {
    let code = code();
    let act = &code[code.find("fn open_link(").unwrap()..code.find("pub(crate) fn actions").unwrap()];
    let act: String = act.split_whitespace().collect();
    assert!(
        act.contains("open_link_with(crate::control_ask_window::caller_ok,"),
        "the caller is judged first, by the ask's own gate"
    );
    assert!(
        act.contains("off_the_ui_thread)"),
        "the opener is the hand-off"
    );
    let hand =
        &code[code.find("fn off_the_ui_thread(").unwrap()..code.find("/// The act:").unwrap()];
    assert!(
        hand.contains("answer_later("),
        "the open runs off the UI thread"
    );
    assert!(
        hand.contains("crate::open_url::open(&address)"),
        "the Lens's own opener"
    );
    assert!(
        !hand.contains("xdg-open") && !code.contains("Command::new"),
        "no opener of its own"
    );
    let defn = &code[code.find("pub(crate) fn open_link_with").unwrap()..];
    let (judged, read) = (
        defn.find("caller()?").unwrap(),
        defn.find("open_with(url").unwrap(),
    );
    assert!(
        judged < read,
        "the caller is judged before the address is read"
    );
    let with = &code[code.find("pub(crate) fn open_with").unwrap()..];
    assert!(with.find("normalized(url)?").unwrap() < with.find("opener(&address)").unwrap());
}
