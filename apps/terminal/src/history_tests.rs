use super::*;

fn ran(command: &str) -> Ran {
    Ran { command: command.into(), dir: Some("/home/a".into()), status: Some(0), hidden: false }
}

fn with_status(command: &str, status: Option<i32>) -> Ran {
    Ran { command: command.into(), dir: Some("/p".into()), status, hidden: false }
}

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_command_is_kept_with_where_when_and_how_it_ended_in_a_private_file() {
    let d = fresh("kept");
    let mut h = History::load(&d);
    assert!(h.record(&ran("cargo test"), 100, false));
    h.flush();
    let again = History::load(&d);
    assert_eq!(again.entries(), [Entry { command: "cargo test".into(), dir: "/home/a".into(), at: 100, status: Some(0) }]);
    assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_not_kept() {
    let d = fresh("not");
    let mut h = History::load(&d);
    let mut at_a_password = ran("hunter2");
    at_a_password.hidden = true;
    for (why, r, private) in [
        ("a leading space is bash's own 'do not remember'", ran(" ls"), false),
        ("a line at a password prompt", at_a_password, false),
        ("Private mode", ran("ls"), true),
        ("an empty line", ran("  "), false),
        ("a command over several lines", ran("echo a\n> b"), false),
        ("an escape in it", ran("echo \x1b[2J"), false),
        ("a token", ran("curl -H 'Authorization: Bearer abc.def' https://x"), false),
        ("a protected file", ran("cat ~/.ssh/id_rsa"), false),
        ("a mysql password", ran("mysql -phunter2"), false),
    ] {
        assert!(!h.record(&r, 1, private), "{why}");
    }
    h.flush();
    assert!(h.entries().is_empty());
    assert!(!d.join(FILE).exists(), "nothing was written");
    for ok in ["ls -la", "git commit -m 'fix the parser'", "cd ~/Documents", "echo it's fine", "ssh -p 2222 host", "mkdir -p a/b"] {
        assert!(h.record(&ran(ok), 1, false), "{ok}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn only_a_command_that_ended_with_status_0_is_kept() {
    let d = fresh("status");
    let mut h = History::load(&d);
    for (status, kept) in [(Some(0), true), (Some(1), false), (Some(2), false), (Some(126), false), (Some(127), false), (Some(130), false), (None, false)] {
        assert_eq!(h.record(&with_status("hunter2", status), 1, false), kept, "{status:?}");
    }
    assert_eq!(h.entries().len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_cap_holds_in_memory_and_the_file_is_cut_down_to_it() {
    let d = fresh("cap");
    let mut h = History::load(&d);
    for n in 0..(CAP + SLACK + 5) {
        h.record(&ran(&format!("echo {n}")), n as u64, false);
        // The writer's queue is short: let it keep up.
        if n % 100 == 0 {
            h.flush();
        }
    }
    h.flush();
    assert_eq!(h.entries().len(), CAP);
    assert_eq!(h.entries().last().unwrap().command, format!("echo {}", CAP + SLACK + 4));
    let lines = std::fs::read_to_string(d.join(FILE)).unwrap().lines().count();
    assert!(lines <= CAP + SLACK, "{lines}");
    assert_eq!(History::load(&d).entries().len(), CAP.min(lines));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_rewrite_that_failed_waits_another_slack_before_it_is_tried_again() {
    let mut b = Backoff::default();
    assert!(!b.due(CAP + SLACK - 1));
    assert!(b.due(CAP + SLACK));
    b.failed(CAP + SLACK);
    assert!(!b.due(CAP + SLACK + 1), "not on the very next command");
    assert!(!b.due(CAP + 2 * SLACK - 1));
    assert!(b.due(CAP + 2 * SLACK));
}

#[test]
fn a_file_that_was_wider_ends_0600_and_a_link_in_its_place_is_refused() {
    use std::os::unix::fs::symlink;
    let d = fresh("mode");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(FILE), "").unwrap();
    std::fs::set_permissions(d.join(FILE), std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut h = History::load(&d);
    assert!(h.record(&ran("echo a"), 1, false));
    h.flush();
    assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(d.join(LOCK)).unwrap().permissions().mode() & 0o777, 0o600);
    // A link where the file is: not read, not written through, replaced and not followed by a rewrite.
    let elsewhere = d.join("elsewhere");
    std::fs::write(&elsewhere, "{\"command\":\"from the link\"}\n").unwrap();
    std::fs::remove_file(d.join(FILE)).unwrap();
    symlink(&elsewhere, d.join(FILE)).unwrap();
    let mut h = History::load(&d);
    assert!(h.entries().is_empty(), "a link is not read");
    h.record(&ran("echo b"), 1, false);
    h.flush();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "{\"command\":\"from the link\"}\n", "not written through");
    Disk { dir: d.clone() }.rewrite();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "{\"command\":\"from the link\"}\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn two_windows_lose_no_line_and_a_row_with_a_control_character_is_dropped() {
    let d = fresh("two");
    let mut one = History::load(&d);
    let mut two = History::load(&d);
    assert!(one.record(&ran("echo from one"), 1, false));
    one.flush();
    assert!(two.record(&ran("echo from two"), 2, false));
    two.flush();
    // One compacts: it re-reads what two wrote first.
    assert_eq!(Disk { dir: d.clone() }.rewrite(), Some(2));
    let all: Vec<_> = History::load(&d).entries().iter().map(|e| e.command.clone()).collect();
    assert_eq!(all, ["echo from one", "echo from two"]);
    // A hand-written row with an escape in it is dropped on load and never written back.
    let mut text = std::fs::read_to_string(d.join(FILE)).unwrap();
    text.push_str("{\"command\":\"echo \\u001b[2Jgone\",\"dir\":\"/\",\"at\":1,\"status\":0}\n");
    std::fs::write(d.join(FILE), text).unwrap();
    assert_eq!(History::load(&d).entries().len(), 2);
    assert_eq!(Disk { dir: d.clone() }.rewrite(), Some(2));
    assert!(!std::fs::read_to_string(d.join(FILE)).unwrap().contains("gone"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_line_cut_short_by_a_full_disk_does_not_swallow_the_next() {
    let d = fresh("cut");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(FILE), "{\"command\":\"echo cut").unwrap();
    let mut h = History::load(&d);
    assert!(h.record(&ran("echo whole"), 1, false));
    h.flush();
    let all: Vec<_> = History::load(&d).entries().iter().map(|e| e.command.clone()).collect();
    assert_eq!(all, ["echo whole"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_lock_held_by_another_window_costs_a_line_and_not_a_wait() {
    use std::os::fd::AsRawFd;
    let d = fresh("lock");
    std::fs::create_dir_all(&d).unwrap();
    let other = open_private(&d.join(LOCK), true).unwrap();
    assert_eq!(unsafe { libc::flock(other.as_raw_fd(), libc::LOCK_EX) }, 0);
    let started = std::time::Instant::now();
    assert!(!Disk { dir: d.clone() }.append(&Entry { command: "echo x".into(), dir: String::new(), at: 0, status: Some(0) }));
    assert!(started.elapsed() < std::time::Duration::from_secs(1), "{:?}", started.elapsed());
    // And the update thread never waits at all: `record` only queues.
    let mut h = History::load(&d);
    let started = std::time::Instant::now();
    assert!(h.record(&ran("echo y"), 1, false));
    assert!(started.elapsed() < std::time::Duration::from_millis(100));
    drop(other);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn only_the_end_of_a_huge_file_is_read() {
    let d = fresh("huge");
    std::fs::create_dir_all(&d).unwrap();
    let line = "{\"command\":\"echo padding padding padding padding padding padding\",\"dir\":\"/\",\"at\":1,\"status\":0}\n";
    let mut big = line.repeat((READ_AT_MOST as usize / line.len()) + 1000);
    big.push_str("{\"command\":\"echo the last\",\"dir\":\"/\",\"at\":2,\"status\":0}\n");
    std::fs::write(d.join(FILE), big).unwrap();
    let h = History::load(&d);
    assert_eq!(h.entries().last().unwrap().command, "echo the last");
    assert!(h.entries().len() <= CAP);
    let _ = std::fs::remove_dir_all(&d);
}
