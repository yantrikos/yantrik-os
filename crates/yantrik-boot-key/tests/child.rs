//! The child that derives: its own session, nothing of the pipe, a place to die first.
mod common;
use common::*;

#[test]
fn the_pipe_is_free_while_the_child_derives() {
    let scene = Scene::new("free", Some(UUID));
    let r = run(scene.command(&scene.prompt(b"correct horse battery staple", 0)));
    assert_eq!(r.out, b"correct horse battery staple");
    // The reader has seen the end. The child, which holds no end of the pipe, is still working.
    let pid = (0..200).find_map(|_| scene.child_pid().or_else(|| { std::thread::sleep(std::time::Duration::from_millis(5)); None })).expect("a child");
    assert!(alive(pid), "the reader saw the end while the child still ran (eof after {:?})", r.eof_after);
    assert!(scene.key_new(10_000).is_some(), "and it finishes");
}

#[test]
fn the_child_is_in_a_session_of_its_own_with_nothing_but_null_and_its_own_pipe() {
    let scene = Scene::new("shape", Some(UUID));
    let mut cmd = scene.command(&scene.prompt(b"pw", 0));
    cmd.env("YANTRIK_BOOT_KEY_FAULT", "child-derive:hang");
    let r = run(cmd);
    assert_eq!(r.out, b"pw");
    let pid = (0..200).find_map(|_| scene.child_pid().or_else(|| { std::thread::sleep(std::time::Duration::from_millis(5)); None })).expect("a child");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let after: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    assert_eq!(after[3].parse::<i32>().unwrap(), pid, "its own session (the session id is its pid)");
    assert_eq!(std::fs::read_to_string(format!("/proc/{pid}/oom_score_adj")).unwrap().trim(), "1000");
    let mut fds: Vec<i32> = std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap().filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect();
    fds.sort();
    assert!(fds.iter().all(|&fd| fd <= 3), "no descriptor above its own pipe: {fds:?}");
    for fd in 0..3 {
        assert_eq!(std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap().to_str().unwrap(), "/dev/null", "fd {fd}");
    }
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

#[test]
fn a_key_that_was_not_finished_is_never_there_to_be_taken() {
    // The file is made and written in one piece: whoever sees 65 bytes sees all of it.
    let scene = Scene::new("whole", Some(UUID));
    run(scene.command(&scene.prompt(b"pw", 0)));
    let text = scene.key_new(10_000).unwrap();
    assert!(text.trim_end().len() == 64 && text.ends_with('\n') && text.trim_end().bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
}

#[test]
fn it_takes_nothing_over_an_existing_key_new_or_a_link() {
    let scene = Scene::new("excl", Some(UUID));
    std::os::unix::fs::symlink("/tmp/boot-key-target-never-written", scene.run().join("key.new")).unwrap();
    run(scene.command(&scene.prompt(b"pw", 0)));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(!std::path::Path::new("/tmp/boot-key-target-never-written").exists());
}
