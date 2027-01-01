use crate::marks::{kind_of, Kind, OWN_APPS, SAFE_APPS};

const SAID: &[&str] = &[
    "shell.show_web_page",
    "calendar.events_between", "calendar.add_event", "calendar.update_own_event", "weather.add_location", "weather.refresh", "clock.now",
    "music.play", "shell.show_screen", "shell.open_app", "shell.set_volume", "get_weather", "os_apps", "web_search", "memory_remember",
    // The person's own: notes, files, memory.
    "notes.read_notes", "notes.open_note", "editor.read", "documents.open", "spreadsheet.get_range", "presentation.show", "image-viewer.open",
    "shell.files_look", "shell.files_open", "shell.files_list", "shell.files_find", "memory_recall", "memory_beliefs", "memory_explain",
];
/// By its name alone nothing is of this answer: a command, a window and a screen are decided where the read happens (`looked`).
const DECIDED_WHERE_READ: &[&str] = &["a command's output", "terminal.run", "browser.go", "browser.text", "shell.focus_window"];
const WHOLE_CHAT: &[&str] = &[
    "email.search", "email.read", "mail.read", "inbox", "vault.get", "browser.password_fill", "card.details", "read_agent", "shell.hand_off",
    "shell.agent_run", "contacts.list", "brand_new_tool", "some.new_thing", "", "an unreadable record of this conversation", "calendar",
    "calendar.list; email.read", "shell.lock_everything", "memory_forget", "notes", "notes.", "snippets.list", "studio.open",
    // Without the app that was described, or the windows that were open, these cannot be told: whole chat.
    "os_describe", "os_perception", "os_screen", "shell.read_screen", "shell.read_mind_view", "shell.screenshot_screen",
];

#[test]
fn what_is_said_is_nothing() {
    for read in SAID {
        assert_eq!(kind_of(read), Kind::Said, "{read}");
    }
}

#[test]
fn what_is_decided_where_it_is_read_cannot_be_told_by_its_name_and_keeps_the_whole_chat() {
    for read in DECIDED_WHERE_READ {
        assert_eq!(kind_of(read), Kind::WholeChat, "{read}");
    }
}

#[test]
fn everything_else_keeps_the_whole_chat_on_the_screen() {
    for read in WHOLE_CHAT {
        assert_eq!(kind_of(read), Kind::WholeChat, "{read:?}");
    }
}

#[test]
fn a_read_that_no_list_names_is_of_the_third_kind() {
    for read in ["vault.unlock", "browser.history", "tomorrow.new_read", "xyz", "email", "shell.new_act_of_next_year"] {
        assert_eq!(kind_of(read), Kind::WholeChat, "{read}");
    }
    for app in SAFE_APPS.iter().chain(OWN_APPS) {
        assert_eq!(kind_of(&format!("{app}.anything")), Kind::Said);
        assert_eq!(kind_of(&format!("{app}.")), Kind::WholeChat, "no action");
    }
}

#[test]
fn nothing_the_bridge_writes_is_let_through_that_no_list_names() {
    let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
    // Every name the bridge writes by itself: `saw_private("...")`, the private reads and the screen reads.
    let mut names: Vec<String> = Vec::new();
    for part in bridge.split("saw_private(\"").skip(1) {
        names.push(part[..part.find('"').unwrap()].to_string());
    }
    let set = |from: &str| -> Vec<String> {
        let at = bridge.find(from).unwrap_or_else(|| panic!("{from}"));
        let rest = &bridge[at..];
        rest[..rest.find('}').unwrap()].split('"').skip(1).step_by(2).map(str::to_string).collect()
    };
    names.extend(set("PRIVATE_READS = {"));
    names.extend(set("SCREEN_READS = {").into_iter().filter(|s| s != "shell").map(|a| format!("shell.{a}")));
    assert!(names.len() >= 8, "{names:?}");
    for name in &names {
        let kind = kind_of(name);
        let named = SAID.contains(&name.as_str());
        assert!(kind == Kind::WholeChat || named, "{name} is let through ({kind:?}) and no list of the tests names it");
    }
    // And the other way: what a list lets through and the bridge does not know by that name is no entry from a guess.
    for name in DECIDED_WHERE_READ {
        let (app, action) = name.split_once('.').unwrap_or((name, ""));
        assert!(name.contains(' ') || bridge.contains(action) || bridge.contains(app), "{name}");
    }
}

#[test]
fn the_bridge_tells_the_desktop_which_app_a_describe_was_about_and_which_kind_of_command_it_ran() {
    let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
    assert!(bridge.contains("saw_private(tool[\"name\"], surface_name(args.get(\"app\")) if tool[\"name\"] == \"os_describe\" else None)"));
    assert!(bridge.contains("(\"app\", app), (\"command\", command)"));
    // Only `agent_run` (`run_command`) is plain; with reach, sealed, a job, an input and the person's Terminal are not.
    assert!(bridge.contains("saw_private(\"a command's output\", command=\"plain\" if args.get(\"action\") == \"agent_run\" else \"other\")"));
    assert!(!bridge.contains("saw_private(\"a command's output\")\n"), "no mark of a command that does not say which kind it was");
}
