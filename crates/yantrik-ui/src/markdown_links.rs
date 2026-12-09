//! Where a link goes, shown before it is pressed. The code is the kit's (`yantrik_ui_kit::reply::links`),
//! shared with every program that draws a reply; the tests stay here because they check the host shown
//! against the host `open_url::normalized` opens, which only the shell has.

#[cfg(test)]
use pulldown_cmark::{Event, Options, Parser, Tag};
#[cfg(test)]
use url::Url;
#[cfg(test)]
pub(crate) use yantrik_ui_kit::reply::links::{escaped, host_label, show_link_targets};
#[cfg(not(test))]
pub(crate) use yantrik_ui_kit::reply::links::show_link_targets;

#[cfg(test)]
mod tests {
    use super::*;

    /// The destinations the parser reads from `markdown`: what `link-clicked` hands on.
    fn destinations(markdown: &str) -> Vec<String> {
        Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH)
            .filter_map(|e| match e {
                Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.to_string()),
                _ => None,
            })
            .collect()
    }

    /// What is shown, and that it is the host of what opens: the note equals the host of the
    /// serialized address `open_url::normalized` hands to the opener.
    fn check(markdown: &str, note: &str) {
        let shown = show_link_targets(markdown);
        assert!(shown.contains(&format!(" ({})", escaped(note))), "{markdown:?} -> {shown:?}");
        assert_eq!(destinations(&shown), destinations(markdown), "the link still goes where it did: {shown:?}");
        let opened = crate::open_url::normalized(&destinations(markdown)[0]).expect("a web link opens");
        let opened = Url::parse(&opened).unwrap();
        assert_eq!(host_label(&opened), note, "shown host is the opened host");
    }

    #[test]
    fn the_host_shown_is_the_host_that_opens() {
        check("[Guide](https://docs.example.com/x?a=1)", "docs.example.com");
        // The deceptive link of the review: the text is one place, the target another.
        check("see [https://bank.example](http://other.example) now", "other.example");
        // `\\` in markdown is one backslash, which a browser reads as `/`: the host is evil.example.
        check("[Guide](https://evil.example\\\\@bank.example)", "evil.example");
        // `\@` is an escaped `@`: userinfo, the host is bank.example.
        check("[Guide](https://evil.example\\@bank.example)", "bank.example");
        check("[a\\]b](http://evil.example)", "evil.example");
        check("[a](https://x.com/a_(b))", "x.com");
        check("[t][r]\n\n[r]: https://r.example", "r.example");
        check("[t](<https://a.example/x>)", "a.example");
        check("[idn](http://bücher.example/)", "xn--bcher-kva.example");
        check("[v6](http://[::1]:8080/)", "[::1]:8080");
        check("[p](https://h.example:8443/a)", "h.example:8443");
    }

    #[test]
    fn a_paren_in_the_address_leaves_the_link_whole() {
        assert_eq!(show_link_targets("[a](https://x.com/a_(b))"), "[a](https://x.com/a_(b)) (x.com)");
        assert_eq!(show_link_targets("[a\\]b](http://evil.example) end"), "[a\\]b](http://evil.example) (evil.example) end");
    }

    #[test]
    fn a_link_that_is_its_own_address_has_no_note() {
        for same in [
            "[https://a.example/](https://a.example)",
            "<https://a.example>",
            "https://a.example/x",
            "![pic](https://a.example/p.png)",
            "`[x](https://a.example)`",
            "no link [here] (at all)",
        ] {
            assert_eq!(show_link_targets(same), same);
        }
    }

    #[test]
    fn a_target_that_is_not_a_web_link_is_plain_text_with_a_note() {
        for bad in ["javascript:alert(1)", "file:///etc/passwd"] {
            let shown = show_link_targets(&format!("see [click me]({bad}) now"));
            assert!(shown.contains("(not a web link)"), "{shown}");
            assert!(destinations(&shown).is_empty(), "not clickable: {shown}");
            assert!(crate::open_url::normalized(bad).is_err());
        }
        let auto = show_link_targets("<javascript:alert(1)>");
        assert!(destinations(&auto).is_empty() && auto.contains("(not a web link)"), "{auto}");
    }

    #[test]
    fn two_links_each_get_their_own_note() {
        assert_eq!(
            show_link_targets("[a](https://one.example) and [b](https://two.example:81)"),
            "[a](https://one.example) (one.example) and [b](https://two.example:81) (two.example:81)"
        );
    }
}
