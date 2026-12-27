use yantrik_web_search::{check, Service, WebSearch};

use super::*;

#[test]
fn ordinary_words_are_kept_exactly_as_written() {
    for said in ["rust async", "café au lait", "日本語 の 検索", "\"exact phrase\" & more 100%", "it's 5 < 6 > 4"] {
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
}

#[test]
fn the_invisible_list_of_the_shell_is_refused_tag_characters_first() {
    let tags: String = "weather Dallas".chars().map(|c| char::from_u32(0xe0000 + c as u32).unwrap()).collect();
    let spelled = format!("weather{tags}");
    assert!(Words::new(&spelled).unwrap_err().contains("hidden"));
    for c in ['\u{e0001}', '\u{e007f}', '\u{e0100}', '\u{e01ef}', '\u{ad}', '\u{34f}', '\u{180e}', '\u{2800}', '\u{3164}', '\u{fff9}', '\u{fffa}', '\u{fffb}', '\u{fe00}'] {
        let words = format!("a{c}b");
        assert!(Words::new(&words).unwrap_err().contains("hidden"), "{c:?}");
    }
}

#[test]
fn a_heart_and_a_word_with_its_joiner_are_kept_and_nothing_else_of_the_kind() {
    for said in ["I \u{2764}\u{fe0f} you", "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}", "\u{915}\u{94d}\u{200d}\u{937}", "\u{1f469}\u{200d}\u{1f467} family"] {
        assert_eq!(Words::new(said).unwrap().as_str(), said);
    }
    for bad in ["\u{fe0f}a", "a \u{fe0f}", "a\u{200d}", "\u{200d}a", "a\u{200d}\u{200d}b", "a \u{200c}b", "a\u{200b}b"] {
        assert!(Words::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_bang_sends_the_search_on_to_another_site_and_is_refused_with_a_sentence() {
    for bang in ["!w Dallas", "Dallas !w", "weather !w Dallas", "!!w Dallas", "\\ Dallas", "\\weather", "weather !ddg", "x !g y", "!a b"] {
        let why = Words::new(bang).unwrap_err();
        assert!(why.contains("bang") && why.contains("another site"), "{bang:?}: {why}");
    }
    for fine in ["Hello!", "5! = 120", "wow ! really", "a != b", "x!y", "Hello! World!", "a \\ b", "path C:\\temp"] {
        assert_eq!(Words::new(fine).unwrap().as_str(), fine);
    }
}

#[test]
fn white_space_of_every_kind_is_an_ordinary_space_in_the_words_and_so_on_the_card() {
    let words = Words::new("a\tb\u{a0}c\u{2003}d\u{3000}e\u{b}f\u{c}g\u{202f}h").unwrap();
    assert_eq!(words.as_str(), "a b c d e f g h");
    assert_eq!(Words::new("\u{a0}\u{3000}x\u{2003}").unwrap().as_str(), "x");
    assert!(Words::new("\u{a0}\u{3000}").unwrap_err().contains("empty"));
    assert!(Words::new("a\tb").is_ok());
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

#[test]
fn a_key_does_not_fit_unseen_between_the_letters_and_a_few_joiners_do_no_harm() {
    let question: String = "which birds sleep on the water".chars().flat_map(|c| [Some(c), (c != ' ').then_some('\u{200d}')]).flatten().collect();
    assert!(Words::new(&question).is_err());
    let persian = "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}";
    assert!(Words::new(persian).is_ok());
    assert!(Words::new(&[persian; 10].join(" ")).is_ok());
    assert!(Words::new(&[persian; 11].join(" ")).is_err(), "more than writing a search needs");
}

#[test]
fn a_bang_behind_a_quote_a_bracket_or_in_full_width_is_a_bang() {
    for bad in ["\"!w Dallas\"", "(!g) secret", "\u{ff01}w Dallas", "Dallas \u{ff01}w", "see [!!w] x", "\"\\evil\"", "\u{ff3c}evil"] {
        assert!(Words::new(bad).is_err(), "{bad}");
    }
    for ok in ["(5!) = 120", "\"Hello!\" song", "a != b", "C:\\Users", "what does ! mean"] {
        assert!(Words::new(ok).is_ok(), "{ok}");
    }
}

#[test]
fn what_looks_the_same_is_sent_the_same() {
    // Spaces between words, an accent written in two ways, another dash or quote: each carried what the card could not show.
    for (said, sent) in [
        ("birds   on \t the\u{a0}\u{a0}water", "birds on the water"),
        ("cafe\u{301}", "caf\u{e9}"),
        ("b\u{2170}rds \u{217c}ike", "birds like"),
        ("\u{ff42}irds \u{fb01}sh", "birds fish"),
        ("what\u{2019}s a mid\u{2011}air \u{201c}stall\u{201d}", "what's a mid-air \"stall\""),
        ("1\u{2236}2 a\u{2215}b \u{2024}", "1:2 a/b ."),
        ("5 \u{b5}m", "5 \u{3bc}m"),
        ("1\u{bd} cup flour, \u{be} cup milk", "1 1/2 cup flour, 3/4 cup milk"),
        ("10\u{b2}\u{b3} m\u{b2} 10\u{207b}\u{2076}", "10^23 m2 10^-6"),
    ] {
        assert_eq!(Words::new(said).unwrap().as_str(), sent);
    }
    // No letter of the review's question can be changed for one that passes for it.
    for bad in ["which birds sleep on the w\u{430}ter", "bird\u{455}", "bi\u{307}rds", "the \u{570}ouse", "sin\u{261}", "\u{1d0f}n", "s\u{3163}eep", "old \u{570}\u{3bf}\u{1d1c}\u{455}\u{435}", "s\u{2502}eep"] {
        let said = Words::new(bad).unwrap_err();
        assert!(said.contains("one alphabet"), "{bad}: {said}");
    }
    // Written in another way, a bang is still one, and a filler nobody sees is still hidden.
    for bad in ["\u{203c}w Dallas", "Dallas \u{1c3}w", "a\u{3164}b", "a\u{ffa0}b"] {
        assert!(Words::new(bad).is_err(), "{bad}");
    }
    assert!(Words::new("\u{41f}\u{443}\u{442}\u{438}\u{43d} news TGF\u{3b2}").is_ok());
}
