//! What the calendar service logs of an event it created: its id, never its title (#2174).
//!
//! The raw `calendar.create_event` line says the same words and is mended the same way, but a test cannot reach it: it answers only
//! the desktop's own programs, and a test binary is not one.

use super::*;

const MARK: &str = "ZZMARKERZZ";

fn caught<'a>(lines: &'a [String], words: &str) -> &'a String {
    lines.iter().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no line said `{words}`: {lines:?}"))
}

#[test]
fn an_event_made_by_add_event_is_logged_by_its_id_and_not_its_title() {
    let (handler, dir) = scratch();
    let (made, lines) = yantrik_log_catch::logged(|| {
        handler.act(
            &act_params(
                "add_event",
                serde_json::json!({ "title": format!("{MARK} dentist"), "start": days_from_now(2), "end": days_from_now(3) }),
                None,
            ),
            at("sensitive", "ask"),
        )
    });
    let made = made.unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(made["accepted"], true);
    let line = caught(&lines, "Created event");
    assert!(line.contains("id="), "the id stays: {line}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
    let _ = std::fs::remove_dir_all(dir);
}
