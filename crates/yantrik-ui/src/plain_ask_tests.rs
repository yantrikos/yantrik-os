use super::*;

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|r| r.to_string()).collect()
}

/// A question was asked: an assertion, so a missing one fails on its own words.
fn asked(plain: Option<Plain>) -> Plain {
    assert!(plain.is_some(), "the card kept its old words where a plain question was due");
    plain.unwrap()
}

#[test]
fn a_page_is_opened_in_the_browser_and_the_card_says_what_a_page_can_do() {
    let plain = asked(open_file(&rows(&["path: ~/lisbon.html"])));
    assert_eq!(plain.title, "Open “lisbon.html” in your browser?");
    assert_eq!(plain.facts, "The page is ~/lisbon.html. A web page can load things and send what is written in it.");
    for page in ["~/site/A.HTM", "/home/me/x.xhtml"] {
        assert!(asked(open_file(&rows(&[&format!("path: {page}")]))).title.ends_with("in your browser?"), "{page}");
    }
}

#[test]
fn another_kind_of_file_is_named_with_its_path_and_no_word_about_pages() {
    let plain = asked(open_file(&rows(&["path: ~/pictures/photo.jpg"])));
    assert_eq!(plain.title, "Open “photo.jpg”?");
    assert_eq!(plain.facts, "The file is ~/pictures/photo.jpg.");
    assert!(!plain.facts.contains("web page"));
    // A name with no stem is not a page: ".html" is a hidden file.
    assert_eq!(asked(open_file(&rows(&["path: ~/.html"]))).title, "Open “.html”?");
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
        assert_eq!(open_file(&odd), None, "{odd:?}");
    }
}

#[test]
fn an_odd_name_cannot_close_the_quotes_or_start_a_line() {
    let plain = asked(open_file(&rows(&["path: ~/a”b\"c.html"])));
    assert_eq!(plain.title, "Open “a\\u201db\\u0022c.html” in your browser?");
    let plain = asked(open_file(&rows(&["path: ~/a\u{202e}b\nc.txt"])));
    assert_eq!(plain.title, "Open “a<U+202E>b\\nc.txt”?");
    assert_eq!(plain.facts, "The file is ~/a<U+202E>b\\nc.txt.");
}

#[test]
fn a_name_longer_than_the_line_is_cut_in_the_middle_and_stands_whole_below() {
    let name = format!("{}.html", "n".repeat(70));
    let plain = asked(open_file(&rows(&[&format!("path: ~/{name}")])));
    let inside = plain.title.strip_prefix("Open “").unwrap().strip_suffix("” in your browser?").unwrap();
    assert_eq!(inside.chars().count(), 40);
    assert!(inside.contains('…') && inside.starts_with("nnn") && inside.ends_with(".html"), "{inside}");
    assert!(plain.facts.contains(&name), "the whole name stands below");
    assert_eq!(cut_middle("abcdef", 6), "abcdef");
    assert_eq!(cut_middle("abcdefg", 6), "abc…fg");
}

#[test]
fn a_local_file_in_its_own_browser_names_the_file_and_its_path() {
    let plain = asked(browse(&rows(&["url: ~/lisbon.html"])));
    assert_eq!(plain.title, "Let it look at “lisbon.html” in its own browser?");
    assert_eq!(plain.facts, "The file is ~/lisbon.html.");
    assert_eq!(asked(browse(&rows(&["new_tab: false", "url: /home/me/a.html"]))).facts, "The file is /home/me/a.html.");
}

#[test]
fn an_address_is_asked_about_without_naming_a_file_and_stands_whole() {
    let plain = asked(browse(&rows(&["url: https://example.org/a?b=c#d"])));
    assert_eq!(plain.title, "Let it open this page in its own browser?");
    assert_eq!(plain.facts, "https://example.org/a?b=c#d");
    assert_eq!(asked(browse(&rows(&["url: HTTP://example.org"]))).facts, "HTTP://example.org");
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
