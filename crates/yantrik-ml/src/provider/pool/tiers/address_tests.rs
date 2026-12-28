use super::*;

#[test]
fn a_tiers_address_is_found_as_an_address() {
    for url in [
        "https://api.groq.com/openai/v1",
        "https://api.groq.com/openai/v1/",
        "HTTPS://API.GROQ.COM/openai/v1",
        "https://api.groq.com:443/openai/v1",
        " https://api.groq.com/openai/v1 ",
    ] {
        assert_eq!(tier_at(url).map(|t| t.id), Some("groq"), "{url}");
    }
}

#[test]
fn another_address_is_not_a_tiers_however_it_begins_or_ends() {
    for url in [
        "https://api.groq.com.example.org/openai/v1",
        "https://example.org/https://api.groq.com/openai/v1",
        "https://api.groq.com@example.org/openai/v1",
        "https://example.org/openai/v1?host=api.groq.com",
        "https://evil-api.groq.com/openai/v1",
        "https://groq.com/openai/v1",
        "http://api.groq.com/openai/v1",
        "https://api.groq.com/openai/v1/chat",
        "https://api.groq.com:8443/openai/v1",
        "https://api.groq.com/other/v1",
        "https://api.groq.com/openai/v1#x",
        "api.groq.com/openai/v1",
        "",
        "not a url",
        "http://127.0.0.1:11434/v1",
    ] {
        assert_eq!(tier_at(url).map(|t| t.id), None, "{url:?}");
    }
}

#[test]
fn only_groqs_row_says_what_its_requests_header_counts() {
    for t in FREE_TIERS {
        let want = if t.id == "groq" { RequestsHeader::Day } else { RequestsHeader::Unused };
        assert_eq!(t.requests_header, want, "{}", t.id);
    }
}

#[test]
fn a_hundred_a_day_is_tight_and_a_thousand_is_not() {
    for (per_day, tight) in [(0, true), (1, true), (100, true), (101, false), (1_000, false), (14_400, false)] {
        assert_eq!(tight_day(per_day), tight, "{per_day}");
    }
    // The same edge as the table's own: a tier of that many a day is tight.
    assert!(tight_day(TIGHT_PER_DAY) && !tight_day(TIGHT_PER_DAY + 1));
}
