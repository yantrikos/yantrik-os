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
fn the_launch_asks_the_rules_of_the_resolved_program_and_the_requester_and_gives_the_pipe_only_when_they_say_so() {
    let dock = read("crates/yantrik-ui/src/wire/dock.rs");
    // The requester is read where the launch is asked, and a mind's launch in Mind View is never the person's.
    let asked = &dock[dock.find("fn spawn_launch(").expect("spawn_launch")..];
    let asked = &asked[..asked.find("\n/// The command that starts one app").expect("its end")];
    assert!(!asked.contains("requester_now"), "spawn_launch never asks: it may be on a worker where nobody is the caller");
    assert!(asked.contains("by_person: bool"), "it is told who asked, as a value");
    assert!(asked.contains("persons_browser, by_person)"), "handed on to the launch");
    // Read by the road that took the request, before `focus_or_start` hops to the `yos-launch` thread.
    let wire = &dock[dock.find("ui.on_launch_app(").expect("on_launch_app")..];
    let read = wire.find("let by_person = asked_by_person();").expect("read in on_launch_app");
    assert!(read < wire.find("focus_or_start(").expect("focus_or_start"), "before the hop");
    assert!(wire.contains("spawn_launch(&id, &bin, &args, None, adapter, false, by_person)"), "carried into the closure as a value");
    assert!(asked.contains("Some((&seat, key.as_deref())), false, false, false)"), "a mind's seat: not the person, no pipe");
    let launch = &dock[dock.find("pub(super) fn launch(").expect("launch")..];
    let launch = &launch[..launch.find("let channel = match").expect("its middle")];
    assert!(launch.contains("by_person: bool"));
    assert!(launch.contains("crate::resident_host::refuses(app_id, bin, &path)"));
    assert!(launch.contains("let day_program = crate::resident_host::gives_the_day(app_id, bin, &path, by_person && seat.is_none());"));
    assert!(launch.contains("let gives_the_day = day_program.is_some();"));
    // What is started is the resolved program and nothing is passed to it: a desktop entry's arguments do not reach it.
    assert!(launch.contains("yantrik_resident_wire::shell::start_for(day_program, path, args)"));
    assert!(dock.contains("if gives_the_day { std::process::Stdio::piped() } else { std::process::Stdio::null() }"), "no other app gets a pipe");
    assert!(dock.contains("shell::listed(&entry.app_id, crate::wire::settings::resident_on())"), "off: not listed anywhere the catalogue reaches");
    // The reaper tells the host the child is gone, so a number that is no longer ours is never signalled.
    assert!(dock.contains("crate::resident_host::exited(pid);"));
}

#[test]
fn the_resolved_program_is_compared_not_the_text_of_exec() {
    let host = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    assert!(host.contains("std::fs::canonicalize(&shell::INSTALLED)") || host.contains("std::fs::canonicalize(shell::INSTALLED)"));
    assert!(host.contains("std::fs::canonicalize(path)"));
    assert!(host.contains("shell::no_pipe_because(") && host.contains("shell::refusal("));
    assert!(host.contains("tracing::warn!"), "a launch with no pipe says why");
}

#[test]
fn a_listing_of_what_can_be_opened_asks_the_switch() {
    let dock = read("crates/yantrik-ui/src/wire/dock.rs");
    let listing = &dock[dock.find("pub fn openable_with(").expect("openable_with")..];
    let listing = &listing[..listing.find("/// Blender's declaration").expect("its end")];
    assert!(listing.contains("yantrik_resident_wire::shell::listed(&surface.id, crate::wire::settings::resident_on())"));
}

#[test]
fn resident_is_among_the_apps_that_are_private_to_the_person() {
    let rc = read("config/labwc/rc.xml");
    let private = rc.lines().find(|l| l.contains("private=\"")).expect("the private list");
    let names: Vec<&str> = private.split("private=\"").nth(1).unwrap().split('"').next().unwrap().split(' ').collect();
    assert!(names.contains(&"yantrik-email") && names.contains(&"yantrik-resident"), "{names:?}");
}

#[test]
fn the_switch_is_off_by_default_is_saved_and_follows_the_audio_rows_in_privacy() {
    let s = read("crates/yantrik-ui/src/wire/settings.rs");
    assert!(s.contains("resident_on: false,"));
    let slint = read("crates/yantrik-ui-slint/ui/settings.slint");
    // Check neighbouring controls, independent of the amount of help text between them.
    let page = slint.split_once("if root.active-category == 5 ").expect("Privacy & Security").1;
    let page = code(page.split("if root.active-category == ").next().unwrap());
    let labels: Vec<_> = page.split("label:").skip(1)
        .filter_map(|tail| tail.trim_start().strip_prefix('"')?.split_once('"').map(|(label, _)| label.trim()))
        .collect();
    let group = [
        "Plain commands without AI", "Answer aloud when I ask aloud", "Voice:",
        "Microphone", "Speakers", "Resident (experimental)",
    ];
    assert!(labels.windows(group.len()).any(|rows| rows == group), "Privacy rows: {labels:?}");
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
    assert!(host.contains("h.offer_checked("), "what is written and when is the wire crate's rule, with the second look");
    // One look at the switch, Private mode and the lock, in one function; everything asks it (the day, the second look, an answer, an opening).
    let one = "shell::guard_for(crate::wire::settings::resident_on(), yantrik_ipc_transport::privacy::is_private(), crate::session_lock::is_locked())";
    assert_eq!(host.matches(one).count(), 1, "the shell's look (`current_guard`) is written once");
    assert!(!host.contains("shell::guard("), "no look at Private mode and the lock that leaves the switch out");
    assert!(host.contains("let guard = current_guard();") && host.contains("&shell::openable, &current_guard)"), "once to decide what to read, once right before the write");
    assert!(host.matches("current_guard() == Guard::Open =>").count() >= 2, "an opening is looked at once more right before it is made");
    assert!(!host.contains("drop(h)"), "the write is made under the hold the second look was made under");
    assert!(host.contains("crate::receipts::checked_since("), "receipts through the checked read, so a file that cannot be read is said");
    assert!(!host.contains("receipts::since("));
    assert!(host.contains("\"inferred\""), "a promise only inferred is left out");
    assert!(host.contains("RUNNING.take()") && host.contains("RUNNING.clear(pid)"));
    assert!(!host.contains("libc::kill(pid") || host.contains("RUNNING.take()"));
    assert!(host.contains(".asked(&line,"), "an index the shell did not hand out does nothing (`asked` resolves it)");
}

#[test]
fn nothing_else_in_the_shell_is_handed_the_day() {
    let dock = read("crates/yantrik-ui/src/wire/dock.rs");
    assert_eq!(dock.matches("crate::resident_host::attach").count(), 1);
    let src = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    assert!(src.contains("const LOOK_EVERY"), "the shell looks on a timer; the host decides whether to write");
}

#[test]
fn the_look_is_found_on_a_thread_of_its_own_with_the_guard_asked_again_and_nothing_of_it_logged() {
    let host = read("crates/yantrik-ui/src/resident_host.rs");
    let code = code(&host);
    // A look is found on a thread of its own, one at a time.
    assert!(code.contains("name(\"yos-resident-trip\".into())") && code.contains("worker::offer(&WORKER, Look {") && code.contains("worker.take()"), "one worker; the newest look replaces one that waits, each with its own host and pipe");
    // The records are read only for a sentence that names a trip, and only while Open.
    let find = &code[code.find("fn find_for(").expect("find_for")..];
    let find = &find[..find.find("pub fn attach(").expect("its end")];
    assert!(find.find("names_a_trip(text)").expect("asked") < find.find("calendar_for_trip()").expect("calendar"), "nothing is read for a sentence that names no trip");
    // The calendar is read in one place: from 60 days back to 400 ahead.
    let calendar = &code[code.find("fn calendar_for_trip(").expect("calendar_for_trip")..];
    let calendar = &calendar[..calendar.find("\n}\n").expect("its end")];
    assert!(calendar.contains("60") && calendar.contains("400") && calendar.contains("fetch_between"), "the calendar from 60 days back to 400 ahead");
    assert!(find.contains("yantrik_say::library::library(&crate::agenda_tick::notes_dir())"));
    for dir in ["Documents", "Downloads", "desktop_dir", "Pictures"] {
        assert!(find.contains(dir), "{dir}");
    }
    assert!(code.contains("if guard == Guard::Open { find_for(&text) }"), "nothing is read under Private mode, the lock or the switch off");
    // The guard is asked once more right before the line is written, under the host's hold.
    assert!(code.contains("h.reply(look, guard, &current_guard,"), "the answer carries the number of its look");
    assert!(code.contains("let mut h = host.lock()"), "the write is under the same hold on the host");
    // Not logged: no log line carries a word, a name, a path or a record of the person.
    for line in code.lines().filter(|l| l.contains("tracing::")) {
        for word in ["text", "found", "path", "name", "files", "notes", "events", "line"] {
            assert!(!line.contains(&format!("{word} =")) && !line.contains(&format!("{word}=")) && !line.contains(&format!("%{word}")) && !line.contains(&format!("?{word}")), "{line}");
        }
    }
    // What a file opens is by the person's own default for it; a note by the Notes app; a place by the Calendar.
    assert!(code.contains("Opening::Calendar =>") && code.contains("Opening::Note =>") && code.contains("Opening::File(path) =>"));
}

#[test]
fn the_wire_reads_files_in_one_place_only_and_the_shell_file_stays_thin() {
    let host = read("crates/yantrik-ui/src/resident_host.rs");
    let code = code(&host);
    assert!(!code.contains("read_dir") && !code.contains("fs::read"), "the walk and the reading of a note are `yantrik_resident_wire::files`");
    assert!(code.contains("yantrik_resident_wire::lines::next_line(") || code.contains("next_line(&mut from, IN_LINE_BYTES)"), "what the app writes is read within 4 KB a line");
    assert!(code.contains("yantrik_resident_wire::files::walk(&roots)") && code.contains("yantrik_resident_wire::files::note_text("));
}

#[test]
fn a_lock_or_private_mode_ends_what_waits_and_what_is_under_way() {
    let host = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    // One counter, kept with the words and with the look, compared before either is used.
    assert!(host.contains("static EPOCH: yantrik_resident_wire::epoch::Epoch"));
    assert!(host.contains("EPOCH.observe("), "every look at the state is seen, so a change is never missed");
    assert!(host.contains("GOING.lock().unwrap_or_else(|e| e.into_inner()).ask(since_start().as_secs(), said, EPOCH.now())"));
    assert!(host.contains(".take(since_start().as_secs(), EPOCH.now())"), "the words are given out only in the epoch they were said in");
    assert!(host.matches("EPOCH.is_current(").count() >= 2, "a look is compared before it is read and again right before it is written");
    assert!(host.contains("pub fn guard_changed()"), "the lock and Private mode say when they change");
    let lock = code(&read("crates/yantrik-ui/src/session_lock.rs"));
    for f in ["pub fn screen_up()", "pub fn screen_down()"] {
        let body = &lock[lock.find(f).expect(f)..];
        let body = &body[..body.find("\n}\n").unwrap()];
        assert!(body.contains("crate::resident_host::guard_changed()"), "{f}");
    }
    let private = code(&read("crates/yantrik-ui/src/private_mode.rs"));
    assert!(private.matches("crate::resident_host::guard_changed()").count() >= 1, "a change of Private mode");
}

#[test]
fn a_go_that_came_to_nothing_says_so_and_keeps_no_words() {
    let host = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    let go = &host[host.find("pub fn go(").expect("go")..];
    let go = &go[..go.find("\n}\n").unwrap()];
    assert!(go.contains("Result<(), Why>"), "what came of it is said, not a bare true");
    assert!(go.contains("GOING.lock().unwrap_or_else(|e| e.into_inner()).forget()"), "words of a start that failed are forgotten");
    assert!(go.contains("why(") && go.contains("is_running(\"resident\")"), "what is so: missing, no pipe, or a Resident that is not ours");
    let said = &host[host.find("pub fn said_a_trip(").expect("said_a_trip")..];
    let said = &said[..said.find("\n}\n").unwrap()];
    assert!(said.contains("Err(why) => why.line()"), "the line says what is so");
    // `live` before `go`.
    assert!(host.contains("live: Option<String>") || host.contains("looking, live"), "the end of Private mode is written before the go");
    let say = code(&read("crates/yantrik-ui/src/say_lane.rs"));
    let arm = &say[say.find("Verdict::Trip { said, line }").expect("the arm")..];
    let arm = &arm[..arm.find("\n").unwrap()];
    assert!(arm.contains("asked: a_mind_can_think().then(|| own_words.to_string())"), "Ask the Mind instead is there when it was read wrong");
}

#[test]
fn the_calendar_is_started_when_resident_is_switched_on() {
    let host = code(&read("crates/yantrik-ui/src/resident_host.rs"));
    let switched = &host[host.find("pub fn switched(").expect("switched")..];
    let switched = &switched[..switched.find("\n}\n").unwrap()];
    assert!(switched.contains("warm_calendar()"), "not at the first question");
    assert!(host.contains("fn warm_calendar()"));
}
