//! The shell's side of Resident lives in `crates/yantrik-ui`, which does not build where this was written. These
//! tests read its source as text (as the repo's other guards do) so that the rules tested in this crate cannot be
//! left out of the glue, or the glue reach for a door it was told not to use, without a test here failing.

fn read(path: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn code(text: &str) -> String {
    text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_launch_asks_the_rules_before_it_starts_and_gives_the_pipe_only_when_they_say_so() {
    let dock = read("crates/yantrik-ui/src/wire/dock.rs");
    assert!(dock.contains("shell::gets_the_day(app_id, resident_on, seat.is_some())"));
    assert!(dock.contains("shell::listed(app_id, resident_on)"));
    assert!(dock.contains("if gives_the_day { std::process::Stdio::piped() } else { std::process::Stdio::null() }"), "no other app gets a pipe");
    assert!(dock.contains("shell::listed(&entry.app_id, crate::wire::settings::resident_on())"), "off: not listed anywhere the catalogue reaches");
}

#[test]
fn the_switch_is_off_by_default_is_saved_with_the_settings_and_sits_beside_the_lens_row() {
    let s = read("crates/yantrik-ui/src/wire/settings.rs");
    assert!(s.contains("resident_on: false,"));
    let slint = read("crates/yantrik-ui-slint/ui/settings.slint");
    let plain = slint.find("Plain commands without AI").expect("the row beside which it sits");
    let resident = slint.find("Resident (experimental)").expect("the row");
    assert!(resident > plain && resident - plain < 1200, "next to the Lens row");
    assert!(slint.contains("in-out property <bool> resident-on: false;"));
    assert!(read("crates/yantrik-ui-slint/ui/app.slint").contains("toggle-resident => { root.toggle-resident(); }"));
    assert!(read("crates/yantrik-ui/src/app_context.rs").contains("ui.set_resident_on(user_settings.resident_on);"));
}

#[test]
fn the_host_reads_records_only_while_the_day_may_be_shown_and_never_through_the_describe_door() {
    let host = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    let open = host.find("Guard::Open => build(&records(").expect("records are read in the open arm");
    let other = host.find("_ => build(&Records {").expect("the other arms read nothing");
    assert!(open < other);
    assert_eq!(host.matches("records(&now)").count(), 1, "read in one place only");
    for door in ["receipts_today", "left_today", "describe shell", "control::"] {
        assert!(!host.contains(door), "{door}");
    }
    assert!(host.contains("shell::guard(yantrik_ipc_transport::privacy::is_private(), crate::session_lock::is_locked())"));
    assert!(host.contains("h.offer_with("), "what is written and when is the wire crate's rule");
    assert!(host.contains(".resolve(&line)"), "an index the shell did not hand out does nothing");
}

#[test]
fn nothing_else_in_the_shell_is_handed_the_day() {
    let dock = read("crates/yantrik-ui/src/wire/dock.rs");
    assert_eq!(dock.matches("crate::resident_host::attach").count(), 1);
    let src = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    assert!(src.contains("const LOOK_EVERY"), "the shell looks on a timer; the host decides whether to write");
}
