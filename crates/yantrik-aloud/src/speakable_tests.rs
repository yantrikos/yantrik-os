use crate::speakable::speakable;

#[test]
fn the_table_of_cases() {
    let cases: &[(&str, Option<&str>)] = &[
        ("**Done**, it is _ready_.", Some("Done, it is ready.")),
        ("See https://example.com/a?b=1 for more.", Some("See a link for more.")),
        ("Read [the guide](https://example.com/guide) first.", Some("Read the guide first.")),
        ("https://example.com/only", None),
        ("It is 50% full.", Some("It is 50 percent full.")),
        ("Due 2026-12-29 at noon.", Some("Due 29 December 2026 at noon.")),
        ("Mail Priya at priya@example.com today.", Some("Mail Priya at an address today.")),
        ("It is in /home/user/notes/a.txt now.", Some("It is in a file now.")),
        ("Commit 9f2c1ab4d7e84c13b5 is in.", Some("Commit is in.")),
        ("Press `Settings` to open it.", Some("Press Settings to open it.")),
        ("Run `rm -rf build && make` to clean.", Some("Run to clean.")),
        ("Nice work 🎉🎉.", Some("Nice work.")),
        ("🎉", None),
        ("---", None),
        ("Tom & Jerry.", Some("Tom and Jerry.")),
    ];
    for (input, want) in cases {
        assert_eq!(speakable(input).as_deref(), *want, "{input}");
    }
}

#[test]
fn html_tags_are_removed_whole_and_a_bare_address_is_a_link() {
    let cases: &[(&str, Option<&str>)] = &[
        ("Hello <b>world</b> and <a href=\"https://x.com/a b\">this</a>.", Some("Hello world and this.")),
        ("Line one<br/>line two<!-- note --> ends.", Some("Line oneline two ends.")),
        ("Two < three and five > four.", Some("Two three and five four.")),
        ("See example.com/page for more.", Some("See a link for more.")),
        ("Go to www.example.org today.", Some("Go to a link today.")),
        ("Try docs.rs or github.com now.", Some("Try a link or a link now.")),
        ("Use ftp://host/file and localhost:8080 too.", Some("Use a link and a link too.")),
        ("Open notes.txt and v1.2 now.", Some("Open notes.txt and v1.2 now.")),
        ("Ping 192.168.1.20 please.", Some("Ping a link please.")),
    ];
    for (input, want) in cases {
        assert_eq!(speakable(input).as_deref(), *want, "{input}");
    }
}
