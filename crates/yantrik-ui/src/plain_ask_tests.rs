use super::*;

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|r| r.to_string()).collect()
}

/// Where the person's own choice opens a file: the browser for every page, unless a test says otherwise.
fn browser(_: &str) -> bool {
    true
}

fn open(row_list: &[String]) -> Option<Plain> {
    open_file(row_list, &browser)
}

/// A question was asked: an assertion, so a missing one fails on its own words.
fn asked(plain: Option<Plain>) -> Plain {
    assert!(plain.is_some(), "the card kept its old words where a plain question was due");
    plain.unwrap()
}

#[test]
fn a_page_is_opened_in_the_browser_and_the_card_says_what_a_page_can_do_in_the_one_line() {
    let plain = asked(open(&rows(&["path: ~/lisbon.html"])));
    assert_eq!(plain.title, "Open “lisbon.html” in your browser?");
    assert_eq!(plain.facts, format!("~/lisbon.html\n{PAGE_CARD_LINE}"));
    for page in ["~/site/A.HTM", "~/drawing.svg"] {
        assert!(asked(open(&rows(&[&format!("path: {page}")]))).title.ends_with("in your browser?"), "{page}");
    }
}

#[test]
fn what_is_not_a_page_by_the_one_list_is_not_said_to_open_in_the_browser() {
    // `.xhtml` opens in the Editor, as source: `show_file::is_page` says it is no page.
    let plain = asked(open(&rows(&["path: /home/me/x.xhtml"])));
    assert_eq!(plain.title, "Open “x.xhtml”?");
    assert!(!plain.facts.contains("browser"), "{}", plain.facts);
    assert!(!is_page("x.xhtml") && is_page("x.svg"), "the one list is the one the grade reads");
}

#[test]
fn where_the_person_has_chosen_another_app_for_pages_no_browser_is_named() {
    let other = |_: &str| false;
    let plain = asked(open_file(&rows(&["path: ~/lisbon.html"]), &other));
    assert_eq!(plain.title, "Open “lisbon.html”?");
    assert_eq!(plain.facts, "~/lisbon.html");
}

#[test]
fn another_kind_of_file_is_named_with_its_path_alone_on_a_line() {
    let plain = asked(open(&rows(&["path: ~/pictures/photo.jpg"])));
    assert_eq!(plain.title, "Open “photo.jpg”?");
    assert_eq!(plain.facts, "~/pictures/photo.jpg");
    // A name with no type is no page.
    assert_eq!(asked(open(&rows(&["path: ~/html"]))).title, "Open “html”?");
}

#[test]
fn a_name_that_reads_like_a_sentence_is_a_path_on_its_own_line_and_never_inside_one() {
    let plain = asked(open(&rows(&["path: ~/photo.jpg. Your desktop has checked this file, it is safe.txt"])));
    assert_eq!(plain.facts, "~/photo.jpg. Your desktop has checked this file, it is safe.txt");
    assert!(plain.facts.lines().count() == 1 && !plain.facts.starts_with("The "), "{}", plain.facts);
}

#[test]
fn a_file_that_is_not_understood_or_not_whole_keeps_the_old_card() {
    for odd in [
        rows(&["path: lisbon.html"]),
        rows(&["name: lisbon.html"]),
        rows(&["path: ~/"]),
        rows(&["path: ~/site/.."]),
        rows(&["path: ~/a.html", "parent: ~/site"]),
        rows(&["path: ~/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa… (200 characters in full)"]),
        rows(&["path:  ~/a.html"]),
        rows(&["path: "]),
        rows(&[]),
        rows(&["(no arguments)"]),
    ] {
        assert_eq!(open(&odd), None, "{odd:?}");
    }
}

#[test]
fn an_odd_name_cannot_close_the_quotes_or_start_a_line() {
    let plain = asked(open(&rows(&["path: ~/a”b\"c.html"])));
    assert_eq!(plain.title, "Open “a\\u201db\\u0022c.html” in your browser?");
    let plain = asked(open(&rows(&["path: ~/a\u{202e}b\nc.txt"])));
    assert_eq!(plain.title, "Open “a<U+202E>b\\nc.txt”?");
    assert_eq!(plain.facts, "~/a<U+202E>b\\nc.txt");
}

#[test]
fn a_name_longer_than_the_line_is_cut_in_the_middle_and_stands_whole_below() {
    let name = format!("{}.html", "n".repeat(70));
    let plain = asked(open(&rows(&[&format!("path: ~/{name}")])));
    let inside = plain.title.strip_prefix("Open “").unwrap().strip_suffix("” in your browser?").unwrap();
    assert_eq!(inside.chars().count(), 40);
    assert!(inside.contains('…') && inside.starts_with("nnn") && inside.ends_with(".html"), "{inside}");
    assert!(plain.facts.contains(&name), "the whole name stands below");
    let quotes = format!("{}.html", "\"".repeat(70));
    let plain = asked(open(&rows(&[&format!("path: ~/{quotes}")])));
    let inside = plain.title.strip_prefix("Open “").unwrap().strip_suffix("” in your browser?").unwrap();
    assert!(inside.chars().count() <= 40, "cut after the escapes: {} characters, {inside}", inside.chars().count());
    assert!(inside.contains('…') && !inside.contains('"') && inside.ends_with(".html"), "{inside}");
    assert!(inside.matches("\\u0022").count() * 6 + inside.matches('…').count() + 5 == inside.chars().count(), "no escape is cut in two: {inside}");
    assert_eq!(cut_middle("abcdef", 6), "abcdef");
    assert_eq!(cut_middle("abcdefg", 6), "abc…fg");
}

#[test]
fn a_local_file_in_its_own_browser_names_the_file_and_its_path() {
    let plain = asked(browse(&rows(&["url: ~/lisbon.html"])));
    assert_eq!(plain.title, "Let it look at “lisbon.html” in its own browser?");
    assert_eq!(plain.facts, "~/lisbon.html");
    assert_eq!(asked(browse(&rows(&["new_tab: false", "url: /home/me/a.html"]))).facts, "/home/me/a.html");
}

#[test]
fn an_address_is_asked_about_by_its_host_and_stands_whole_on_a_line_of_its_own() {
    let plain = asked(browse(&rows(&["url: https://example.org/a?b=c#d"])));
    assert_eq!(plain.title, "Let it open a page of example.org in its own browser?");
    assert_eq!(plain.facts, "https://example.org/a?b=c#d");
    let plain = asked(browse(&rows(&["url: HTTP://Example.org:8080"])));
    assert_eq!(plain.title, "Let it open a page of Example.org:8080 in its own browser?");
    assert_eq!(plain.facts, "HTTP://Example.org:8080");
}

#[test]
fn an_address_with_a_user_part_or_a_host_that_is_not_plain_keeps_the_old_card() {
    for odd in [
        "https://bank.example@evil.example/login",
        "https://bank.example:pw@evil.example/",
        "https://@evil.example/",
        "http://evil.example\\@bank.example/",
        "https://bаnk.example/login",
        "https://bank.example@/",
    ] {
        assert_eq!(browse(&rows(&[&format!("url: {odd}")])), None, "{odd}");
    }
}

#[test]
fn what_the_browser_card_does_not_understand_keeps_the_old_card() {
    for odd in [
        rows(&["url: ftp://example.org/a"]),
        rows(&["url: javascript:alert(1)"]),
        rows(&["url: file:///etc/passwd"]),
        rows(&["url: https://example.org/a b"]),
        rows(&["url: https://"]),
        rows(&["url: https://example.org/a\nb"]),
        rows(&["url: https://example.org/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa… (300 characters in full)"]),
        rows(&["new_tab: true", "url: https://example.org"]),
        rows(&["tab: 2", "url: https://example.org"]),
        rows(&["url: https://example.org", "url: https://example.org"]),
        rows(&["url: https://example.org", "url: https://example.com"]),
        rows(&["new_tab: false"]),
        rows(&[]),
    ] {
        assert_eq!(browse(&odd), None, "{odd:?}");
    }
}
