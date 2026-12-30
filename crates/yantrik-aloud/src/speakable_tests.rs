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
        ("Line one<br/>line two<!-- note --> ends.", Some("Line one line two ends.")),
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

#[test]
fn times_are_said_as_a_person_says_them() {
    let cases: &[(&str, &str)] = &[
        ("Meet at 09:00.", "Meet at nine o'clock."),
        ("Meet at 9:30 sharp.", "Meet at nine thirty sharp."),
        ("It ends at 21:15 today.", "It ends at nine fifteen in the evening today."),
        ("It ends at 14:45 today.", "It ends at two forty-five in the afternoon today."),
        ("Lunch at 12:00 today.", "Lunch at noon today."),
        ("Closed at 00:00 today.", "Closed at midnight today."),
        ("Wake at 07:05 now.", "Wake at seven oh five now."),
        ("Wake at 9:15 PM now.", "Wake at nine fifteen in the evening now."),
        ("Wake at 9:15 am now.", "Wake at nine fifteen now."),
        ("A screen of 16:9 shape.", "A screen of 16:9 shape."),
    ];
    for (input, want) in cases {
        assert_eq!(speakable(input).as_deref(), Some(*want), "{input}");
    }
}

#[test]
fn weekdays_and_months_are_said_whole() {
    let cases: &[(&str, &str)] = &[
        ("See you Wed 30 Dec at noon.", "See you Wednesday, the 30th of December at noon."),
        ("See you Mon, 1 Jan here.", "See you Monday, the 1st of January here."),
        ("It is due Dec 22 then.", "It is due December the 22nd then."),
        ("On 3 Mar we meet.", "On the 3rd of March we meet."),
        ("The sun sat low.", "The sun sat low."),
        ("Mon amis are here.", "Mon amis are here."),
    ];
    for (input, want) in cases {
        assert_eq!(speakable(input).as_deref(), Some(*want), "{input}");
    }
}

#[test]
fn units_signs_and_formulas_are_said_or_left_out() {
    let cases: &[(&str, &str)] = &[
        ("It is 21\u{b0}C outside.", "It is 21 degrees Celsius outside."),
        ("It is 70 \u{b0}F outside.", "It is 70 degrees Fahrenheit outside."),
        ("Wind at 50 km/h today.", "Wind at 50 kilometres per hour today."),
        ("You have 16GB of memory.", "You have 16 gigabytes of memory."),
        ("You have 512 MB left.", "You have 512 megabytes left."),
        ("It weighs 23 kg in all.", "It weighs 23 kilograms in all."),
        ("It is 50 % full.", "It is 50 percent full."),
        ("It takes ~5 minutes.", "It takes about 5 minutes."),
        ("It takes ~ 5 minutes.", "It takes about 5 minutes."),
        ("Use tea, e.g. green tea.", "Use tea, for example green tea."),
        ("Tea vs. coffee is old.", "Tea versus coffee is old."),
        ("That is, i.e. the end.", "That is, that is the end."),
        ("Open Settings -> Voice now.", "Open Settings, Voice now."),
        ("Open Settings => Voice now.", "Open Settings, Voice now."),
        ("Open Settings \u{2192} Voice now.", "Open Settings, Voice now."),
        ("Blue scatters more (1/\u{3bb}\u{2074}) than red.", "Blue scatters more than red."),
        ("Blue scatters as 1/\u{3bb}\u{2074} here.", "Blue scatters as here."),
    ];
    for (input, want) in cases {
        assert_eq!(speakable(input).as_deref(), Some(*want), "{input}");
    }
}
