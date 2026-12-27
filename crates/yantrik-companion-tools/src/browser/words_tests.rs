use yantrik_web_search::{check, Service, WebSearch};

use super::*;

#[test]
fn ordinary_words_are_kept_exactly_as_written() {
    for said in ["rust async", "café au lait", "日本語 の 検索", "\"exact phrase\" & more 100%", "a  b   c", "it's 5 < 6 > 4"] {
        assert_eq!(Words::new(said).unwrap().as_str(), said);
    }
    assert_eq!(Words::new("  padded \t").unwrap().as_str(), "padded", "the ends are trimmed, not refused");
}

#[test]
fn nothing_and_too_much_are_refused_with_a_sentence() {
    for blank in ["", "   ", "\n"] {
        assert!(Words::new(blank).unwrap_err().contains("empty"), "{blank:?}");
    }
    assert!(Words::new(&"x".repeat(300)).is_ok());
    assert!(Words::new(&"日".repeat(300)).is_ok(), "characters, not bytes");
    let long = Words::new(&"x".repeat(301)).unwrap_err();
    assert!(long.contains("300"), "{long}");
}

#[test]
fn hidden_characters_direction_marks_and_line_breaks_are_refused_and_named() {
    for hidden in ["a\u{0}b", "a\u{7}b", "a\u{200b}b", "a\u{200e}b", "a\u{202e}b", "a\u{2066}b", "a\u{2069}b", "a\u{061c}b", "a\u{feff}b", "a\u{2060}b", "a\u{7f}b"] {
        let why = Words::new(hidden).unwrap_err();
        assert!(why.contains("hidden") || why.contains("control"), "{hidden:?}: {why}");
    }
    for broken in ["a\nb", "a\r\nb", "a\u{2028}b", "a\u{2029}b", "a\u{85}b"] {
        assert!(Words::new(broken).unwrap_err().contains("line break"), "{broken:?}");
    }
    assert!(Words::new("a\tb").is_err(), "a tab inside is a control character");
}

fn on(url: &str) -> Place {
    Place::of(WebSearch { service: Service::Searxng, searxng_url: url.into(), saved_at: String::new(), unreadable: None }.target())
}

#[test]
fn the_card_says_where_the_words_go_and_never_the_address_of_the_searxng() {
    assert_eq!(Place::of(WebSearch::default().target()).shown(), "DuckDuckGo, and Google if that fails");
    let searxng = on("http://192.168.4.42:8888");
    assert!(matches!(searxng, Place::Searxng(_)));
    assert_eq!(searxng.shown(), "your SearXNG");
    let bad = on("http://search.example.com");
    assert!(matches!(bad, Place::Unusable(_)));
    assert!(bad.shown().starts_with("cannot be used, because "), "{}", bad.shown());
    assert!(!bad.shown().contains("192.168"));
    let unreadable = Place::of(yantrik_web_search::from_yaml("service: [searxng\n  : :").target());
    assert!(unreadable.shown().starts_with("cannot be used, because "), "{}", unreadable.shown());
}

#[test]
fn another_address_is_another_place() {
    assert_eq!(on("http://127.0.0.1:8888"), on("http://127.0.0.1:8888"));
    assert_ne!(on("http://127.0.0.1:8888"), on("http://127.0.0.1:9999"));
    assert_ne!(on("http://127.0.0.1:8888"), Place::Browser);
    assert!(check("http://127.0.0.1:8888").is_ok());
}
