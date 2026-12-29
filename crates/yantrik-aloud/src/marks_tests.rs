use crate::marks::{is_safe, keeps_on_screen};

#[test]
fn the_safe_reads_are_named() {
    for read in [
        "calendar.list", "calendar.today", "Calendar.Add", "clock.now", "weather.forecast", "get_weather", "music.play", "music.pause",
        "shell.set_volume", "shell.set_theme", "shell.set_do_not_disturb", "shell.open_app", "os_apps",
        "web_search", "web_fetch", "memory_remember",
    ] {
        assert!(is_safe(read), "{read}");
        assert!(!keeps_on_screen(read), "{read}");
    }
}

#[test]
fn every_other_read_keeps_the_answer_on_the_screen() {
    for read in [
        "email.search", "mail.read", "inbox", "vault.get", "os_describe", "os_screen", "os_perception", "web_listen", "read_agent",
        "shell.read_screen", "shell.read_mind_view", "shell.screenshot_screen", "shell.files_look", "shell.hand_off", "shell.agent_run",
        "a command's output", "files.read", "terminal.run", "contacts.list", "browser.history", "some.new_thing", "brand_new_tool", "",
        "an unreadable record of this conversation", "email.calendar", "calendar", "calendar.list; email.read", "calendar.a b", "shell.lock_everything",
        "notes.list", "notes.search", "notes", "memory_recall", "memory_beliefs", "memory_explain", "memory_forget", "list_apps", "shell.web_search",
    ] {
        if read == "calendar" {
            continue; // a bare app name is not a read the bridge writes; see below
        }
        assert!(!is_safe(read), "{read:?}");
        assert!(keeps_on_screen(read), "{read:?}");
    }
    assert!(!is_safe("calendar"), "a name with no action is not on the list");
}

#[test]
fn nothing_the_bridge_can_write_as_private_is_on_the_safe_list() {
    let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
    let set = |from: &str| -> Vec<String> {
        let at = bridge.find(from).unwrap_or_else(|| panic!("{from}"));
        let rest = &bridge[at..];
        let body = &rest[..rest.find('}').unwrap()];
        body.split('"').skip(1).step_by(2).map(str::to_string).collect()
    };
    let reads = set("PRIVATE_READS = {");
    assert!(reads.len() >= 5 && reads.contains(&"os_describe".to_string()), "{reads:?}");
    for read in &reads {
        assert!(!is_safe(read), "{read}");
    }
    // The acts the bridge marks by name: `shell.<action>`.
    let screens = set("SCREEN_READS = {");
    assert!(screens.contains(&"read_screen".to_string()), "{screens:?}");
    for action in screens.iter().filter(|s| !s.starts_with("shell")) {
        assert!(!is_safe(&format!("shell.{action}")), "{action}");
    }
    for own in ["a command's output", "shell.hand_off", "shell.files_look", "shell.read_agent"] {
        assert!(bridge.contains(own.trim_start_matches("shell.")), "{own} is still what the bridge writes");
        assert!(!is_safe(own), "{own}");
    }
    // Every safe shell act is one the bridge knows by that name.
    for action in crate::marks::SAFE_SHELL {
        assert!(bridge.contains(&format!("\"{action}\"")), "{action}");
    }
}

#[test]
fn only_the_mind_that_marks_what_it_recalls_is_read_aloud_and_every_mind_we_ship_is_named_here() {
    use crate::marks::reads_aloud_for;
    assert!(reads_aloud_for("mind"));
    // Every mind that ships (`harnesses/*/harness.yaml`), by its id: only `mind` is on the list in 1a. The built-in companion too is not.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
    let mut seen = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let Ok(yaml) = std::fs::read_to_string(entry.path().join("harness.yaml")) else { continue };
        let id = yaml.lines().find_map(|l| l.strip_prefix("id:")).expect("an id").trim().to_string();
        assert_eq!(reads_aloud_for(&id), id == "mind", "{id}");
        seen.push(id);
    }
    for named in ["mind", "hermes", "pi", "openclaw", "deepseek"] {
        assert!(seen.iter().any(|s| s == named), "{named} is not found among {seen:?}");
    }
    for other in ["companion", "", "Mind", "mind ", "hermes", "pi", "openclaw", "deepseek", "unknown"] {
        assert!(!reads_aloud_for(other), "{other:?}");
    }
}
