use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::ending::{end_in_background, wait_for_endings};

fn sleeper() -> std::process::Child {
    Command::new("sleep").arg("30").stdin(Stdio::null()).spawn().expect("sleep")
}

fn gone(pid: u32) -> bool {
    !std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn the_end_waits_for_the_endings_that_the_stop_handed_to_another_thread() {
    let (a, b) = (sleeper(), sleeper());
    let pids = [a.id(), b.id()];
    let began = Instant::now();
    end_in_background(vec![a, b]);
    assert!(began.elapsed() < Duration::from_millis(500), "the stop itself does not wait");
    assert!(wait_for_endings(Duration::from_secs(1)), "the endings finished within a second");
    assert!(pids.iter().all(|p| gone(*p)), "both programs are ended and reaped when the wait returns");
}

#[test]
fn with_nothing_to_end_the_wait_returns_at_once() {
    let began = Instant::now();
    assert!(wait_for_endings(Duration::from_secs(1)));
    assert!(began.elapsed() < Duration::from_millis(200));
    end_in_background(Vec::new());
    assert!(wait_for_endings(Duration::from_secs(1)));
}
