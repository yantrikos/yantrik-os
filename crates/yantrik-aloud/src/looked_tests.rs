use crate::looked::{describe_kind, kind_when_read, screen_kind, Seen};
use crate::marks::Kind;

fn seen<'a>(known: bool, open: Option<&'a [String]>) -> Seen<'a> {
    Seen { known, open, notices: Some(&[]), command: None }
}

fn open(ids: &[&str]) -> Option<Vec<String>> {
    Some(ids.iter().map(|s| s.to_string()).collect())
}

#[test]
fn describing_an_app_of_the_safe_list_is_said() {
    for app in ["weather", "calendar", "clock", "music", "Weather", " app-weather ", "app-calendar"] {
        assert_eq!(describe_kind(Some(app), &seen(true, open(&["mail"]).as_deref())), Kind::Said, "{app}");
    }
}

#[test]
fn describing_the_desktop_is_said_and_with_mail_the_vault_or_a_browser_open_it_is_of_this_answer() {
    assert_eq!(describe_kind(Some("shell"), &seen(true, open(&[]).as_deref())), Kind::Said);
    assert_eq!(describe_kind(Some("shell"), &seen(true, open(&["notes", "calendar"]).as_deref())), Kind::Said);
    for window in ["email", "mail", "vault", "browser", "firefox", "Chromium", "app-email", "terminal", "geary"] {
        assert_eq!(describe_kind(Some("shell"), &seen(true, open(&["notes", window]).as_deref())), Kind::ThisAnswer, "{window}");
    }
}

#[test]
fn what_cannot_be_told_is_of_the_third_kind() {
    assert_eq!(describe_kind(None, &seen(true, open(&[]).as_deref())), Kind::WholeChat, "no app");
    assert_eq!(describe_kind(Some(""), &seen(true, open(&[]).as_deref())), Kind::WholeChat, "no name");
    assert_eq!(describe_kind(Some("shell"), &seen(true, None)), Kind::WholeChat, "windows unknown");
    assert_eq!(describe_kind(Some("weather"), &seen(false, open(&[]).as_deref())), Kind::WholeChat, "the shell does not know an app of that name");
    assert_eq!(describe_kind(Some("email"), &seen(true, open(&[]).as_deref())), Kind::WholeChat);
    assert_eq!(describe_kind(Some("mail"), &seen(true, open(&[]).as_deref())), Kind::WholeChat);
    assert_eq!(describe_kind(Some("vault"), &seen(true, open(&[]).as_deref())), Kind::WholeChat);
    assert_eq!(describe_kind(Some("snippets"), &seen(true, open(&[]).as_deref())), Kind::WholeChat, "an app that is not on the list");
    assert_eq!(describe_kind(Some("notes"), &seen(false, open(&[]).as_deref())), Kind::WholeChat, "not the one the shell knows");
    assert_eq!(describe_kind(Some("brand-new-app"), &seen(true, open(&[]).as_deref())), Kind::WholeChat);
    assert_eq!(describe_kind(Some("weather; email"), &seen(true, open(&[]).as_deref())), Kind::WholeChat);
}

#[test]
fn describing_an_app_that_holds_the_persons_notes_or_files_is_said() {
    for app in crate::marks::OWN_APPS {
        assert_eq!(describe_kind(Some(app), &seen(true, open(&["email", "browser"]).as_deref())), Kind::Said, "{app}");
    }
}

#[test]
fn a_read_of_the_whole_screen_is_of_this_answer_unless_mail_the_vault_or_a_browser_is_open() {
    assert_eq!(screen_kind(open(&[]).as_deref()), Kind::ThisAnswer);
    assert_eq!(screen_kind(open(&["notes"]).as_deref()), Kind::ThisAnswer);
    assert_eq!(screen_kind(open(&["notes", "email"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(open(&["notes", "geary"]).as_deref()), Kind::WholeChat, "a window nobody has named is private");
    assert_eq!(screen_kind(open(&["vault"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(open(&["browser"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(None), Kind::WholeChat, "what was open cannot be told");
}

#[test]
fn the_read_decides_by_its_name() {
    let none = open(&[]);
    let w = none.as_deref();
    assert_eq!(kind_when_read("os_describe", Some("weather"), &seen(true, w)), Kind::Said);
    assert_eq!(kind_when_read("os_describe", Some("shell"), &seen(true, w)), Kind::Said);
    assert_eq!(kind_when_read("os_describe", None, &seen(true, w)), Kind::WholeChat);
    for screen in ["os_perception", "os_screen", "shell.read_screen", "shell.read_mind_view"] {
        assert_eq!(kind_when_read(screen, None, &seen(true, w)), Kind::ThisAnswer, "{screen}");
        assert_eq!(kind_when_read(screen, None, &seen(true, open(&["email"]).as_deref())), Kind::WholeChat, "{screen}");
        assert_eq!(kind_when_read(screen, None, &seen(true, None)), Kind::WholeChat, "{screen}");
    }
    // A screenshot is a picture of everything, and is not on the list of this answer.
    assert_eq!(kind_when_read("shell.screenshot_screen", None, &seen(true, w)), Kind::WholeChat);
    // Any other read goes by its name alone, whatever app it names.
    assert_eq!(kind_when_read("email.search", Some("weather"), &seen(true, w)), Kind::WholeChat);
    assert_eq!(kind_when_read("calendar.list", Some("email"), &seen(true, w)), Kind::Said);
    assert_eq!(kind_when_read("terminal.run", None, &seen(true, w)), Kind::WholeChat, "the person's own Terminal");
}
