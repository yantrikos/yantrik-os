//! The browser tools navigate the web, never the person's disk: a local page can frame other
//! local files, and the mind can read the screen back (#942).

use super::{open_url_for_mind, open_url_refusal, open_url_shape, validate_url};

#[test]
fn a_local_or_scripted_address_is_refused() {
    for url in [
        "file:///etc/passwd",
        "file:///home/p/.ssh/id_ed25519",
        "FILE:///etc/passwd",
        " file:///etc/passwd",
        "view-source:file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<iframe src=file:///etc/passwd>",
        "chrome://settings",
        "about:blank",
    ] {
        assert!(validate_url(url).is_err(), "{url}");
    }
    assert!(validate_url("https://example.com/a").is_ok());
}

#[test]
fn a_link_a_mind_opens_is_refused_when_it_leads_to_this_machine_or_the_home_network() {
    for url in [
        "http://localhost:3000/", "http://127.0.0.1/", "https://localhost/", "https://127.0.0.1:8080/", "https://192.168.1.1/",
        "https://10.0.0.5/admin", "https://169.254.169.254/latest", "https://[::1]/", "https://[::ffff:10.0.0.1]/", "https://user:pw@example.com/",
    ] {
        // Refused before any browser is looked for or launched.
        let said = open_url_for_mind(url);
        assert!(said.starts_with("Error:"), "{url}: {said}");
        assert!(!said.contains("pw@"), "{said}");
    }
}

#[test]
fn a_link_is_opened_as_it_was_parsed_and_one_two_readers_would_read_differently_is_refused() {
    // Chromium ends a host at `\` and drops a tab, as the check does; the check must still not rely on it.
    for url in ["https://example.com\\@127.0.0.1:7443/", "https://example.com\t@127.0.0.1/", "https://example.com/a b", "https://example.com/\u{200b}"] {
        let refused = open_url_refusal(url).unwrap_err();
        assert!(refused.contains("backslash, white space or a hidden character"), "{url:?}: {refused}");
    }
    assert!(open_url_refusal("https://example.com%5c@127.0.0.1/").unwrap_err().contains("user name or password"));
    // Ordinary addresses that were refused while the text itself went to the browser.
    for (url, given) in [
        ("https://zh.wikipedia.org/wiki/中文", "https://zh.wikipedia.org/wiki/%E4%B8%AD%E6%96%87"),
        ("https://de.wikipedia.org/wiki/Köln", "https://de.wikipedia.org/wiki/K%C3%B6ln"),
        ("https://example.com/s?q=a&page=2;x$1", "https://example.com/s?q=a&page=2;x$1"),
        ("https://example.com/s?path=C%3A%5CUsers", "https://example.com/s?path=C%3A%5CUsers"),
        (" https://example.com/a \n", "https://example.com/a"),
    ] {
        assert_eq!(open_url_shape(url).as_deref(), Ok(given), "{url:?}");
    }
}

/// With no browser up `open_url` goes the way of `launch_browser`, whose rule for a text as written refused `&` there.
#[test]
fn an_address_open_url_has_parsed_is_not_judged_again_as_a_text() {
    let said = super::launch_browser(&serde_json::json!({ "url": "https://example.com/s?q=a&page=2" }));
    assert!(!said.contains("invalid characters"), "{said}");
    let db = yantrikdb_core::YantrikDB::new(":memory:", 384).expect("in-memory database");
    let ctx = crate::ToolContext { db: &db, max_permission: crate::PermissionLevel::Standard, registry_metadata: None, task_manager: None, incognito: false, agent_spawner: None };
    let said = crate::Tool::execute(&super::LaunchBrowserTool, &ctx, &serde_json::json!({ "url": "file:///etc/passwd" }));
    assert!(said.starts_with("Error:"), "{said}");
}
