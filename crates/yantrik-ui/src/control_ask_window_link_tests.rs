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
        open_with("https://example.com", |_| Err("no browser".into())),
        Err("no browser".into())
    );
}

#[test]
fn nobody_is_the_locator_but_the_locator_for_links_too() {
    // Outside a control call there is no caller, so the kernel cannot vouch for one: refused, and
    // nothing is opened (an opener that ran would fail this process's xdg-open, not return Ok).
    let refused = open_link(&serde_json::json!({ "url": "https://example.com" })).unwrap_err();
    assert!(
        refused.contains("would not say which process") || refused.contains("agent"),
        "{refused}"
    );
}
