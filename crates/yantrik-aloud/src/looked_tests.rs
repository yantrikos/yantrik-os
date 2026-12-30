use crate::looked::{describe_kind, kind_when_read, screen_kind};
use crate::marks::Kind;

fn open(ids: &[&str]) -> Option<Vec<String>> {
    Some(ids.iter().map(|s| s.to_string()).collect())
}

#[test]
fn describing_an_app_of_the_safe_list_is_said() {
    for app in ["weather", "calendar", "clock", "music", "Weather", " app-weather ", "app-calendar"] {
        assert_eq!(describe_kind(Some(app), true, open(&["mail"]).as_deref()), Kind::Said, "{app}");
    }
}

#[test]
fn describing_the_desktop_is_said_and_with_mail_the_vault_or_a_browser_open_it_is_of_this_answer() {
    assert_eq!(describe_kind(Some("shell"), true, open(&[]).as_deref()), Kind::Said);
    assert_eq!(describe_kind(Some("shell"), true, open(&["notes", "terminal"]).as_deref()), Kind::Said);
    for window in ["email", "mail", "vault", "browser", "firefox", "Chromium", "app-email"] {
        assert_eq!(describe_kind(Some("shell"), true, open(&["notes", window]).as_deref()), Kind::ThisAnswer, "{window}");
    }
}

#[test]
fn what_cannot_be_told_is_of_the_third_kind() {
    assert_eq!(describe_kind(None, true, open(&[]).as_deref()), Kind::WholeChat, "no app");
    assert_eq!(describe_kind(Some(""), true, open(&[]).as_deref()), Kind::WholeChat, "no name");
    assert_eq!(describe_kind(Some("shell"), true, None), Kind::WholeChat, "windows unknown");
    assert_eq!(describe_kind(Some("weather"), false, open(&[]).as_deref()), Kind::WholeChat, "the shell does not know an app of that name");
    assert_eq!(describe_kind(Some("email"), true, open(&[]).as_deref()), Kind::WholeChat);
    assert_eq!(describe_kind(Some("mail"), true, open(&[]).as_deref()), Kind::WholeChat);
    assert_eq!(describe_kind(Some("vault"), true, open(&[]).as_deref()), Kind::WholeChat);
    assert_eq!(describe_kind(Some("snippets"), true, open(&[]).as_deref()), Kind::WholeChat, "an app that is not on the list");
    assert_eq!(describe_kind(Some("notes"), false, open(&[]).as_deref()), Kind::WholeChat, "not the one the shell knows");
    assert_eq!(describe_kind(Some("brand-new-app"), true, open(&[]).as_deref()), Kind::WholeChat);
    assert_eq!(describe_kind(Some("weather; email"), true, open(&[]).as_deref()), Kind::WholeChat);
}

#[test]
fn describing_an_app_that_holds_the_persons_notes_or_files_is_said() {
    for app in crate::marks::OWN_APPS {
        assert_eq!(describe_kind(Some(app), true, open(&["email", "browser"]).as_deref()), Kind::Said, "{app}");
    }
}

#[test]
fn a_read_of_the_whole_screen_is_of_this_answer_unless_mail_the_vault_or_a_browser_is_open() {
    assert_eq!(screen_kind(open(&[]).as_deref()), Kind::ThisAnswer);
    assert_eq!(screen_kind(open(&["notes"]).as_deref()), Kind::ThisAnswer);
    assert_eq!(screen_kind(open(&["notes", "email"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(open(&["vault"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(open(&["browser"]).as_deref()), Kind::WholeChat);
    assert_eq!(screen_kind(None), Kind::WholeChat, "what was open cannot be told");
}

#[test]
fn the_read_decides_by_its_name() {
    let none = open(&[]);
    let w = none.as_deref();
    assert_eq!(kind_when_read("os_describe", Some("weather"), true, w), Kind::Said);
    assert_eq!(kind_when_read("os_describe", Some("shell"), true, w), Kind::Said);
    assert_eq!(kind_when_read("os_describe", None, true, w), Kind::WholeChat);
    for screen in ["os_perception", "os_screen", "shell.read_screen", "shell.read_mind_view"] {
        assert_eq!(kind_when_read(screen, None, true, w), Kind::ThisAnswer, "{screen}");
        assert_eq!(kind_when_read(screen, None, true, open(&["email"]).as_deref()), Kind::WholeChat, "{screen}");
        assert_eq!(kind_when_read(screen, None, true, None), Kind::WholeChat, "{screen}");
    }
    // A screenshot is a picture of everything, and is not on the list of this answer.
    assert_eq!(kind_when_read("shell.screenshot_screen", None, true, w), Kind::WholeChat);
    // Any other read goes by its name alone, whatever app it names.
    assert_eq!(kind_when_read("email.search", Some("weather"), true, w), Kind::WholeChat);
    assert_eq!(kind_when_read("calendar.list", Some("email"), true, w), Kind::Said);
    assert_eq!(kind_when_read("terminal.run", None, true, w), Kind::ThisAnswer);
}
