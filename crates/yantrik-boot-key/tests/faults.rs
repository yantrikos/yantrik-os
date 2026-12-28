//! `boot-key` hangs or dies, at each point: the bytes either went on or did not, the mark says
//! which kind of failure it was, and no half key is ever taken for a key.
#![cfg(feature = "fault-injection")]
mod common;
use common::*;

fn faulty(scene: &Scene, fault: &str, typed: &[u8]) -> Run {
    let mut cmd = scene.command(&scene.prompt(typed, 0));
    cmd.env("YANTRIK_BOOT_KEY_FAULT", fault).env("YANTRIK_BOOT_KEY_BUDGET_MS", "400");
    run(cmd)
}

#[test]
fn it_hangs_before_passing_the_bytes_on() {
    let scene = Scene::new("hang-before", Some(UUID));
    let r = faulty(&scene, "after-read:hang", b"pw");
    assert!(r.ended_after.as_millis() < 5000, "bounded, once the bytes were read: {:?}", r.ended_after);
    assert!(r.out.is_empty(), "nothing went on");
    assert_ne!(r.code, Some(0));
    assert!(scene.mark().exists(), "failed in this boot: the mark stays");
    assert!(scene.key_new(500).is_none());
}

#[test]
fn it_hangs_after_passing_the_bytes_on() {
    let scene = Scene::new("hang-after", Some(UUID));
    let r = faulty(&scene, "after-pass:hang", b"pw");
    assert_eq!(r.out, b"pw");
    assert!(r.ended_after.as_millis() < 5000, "bounded: {:?}", r.ended_after);
    assert_eq!(r.code, Some(0), "the prompt's own code");
    assert!(!scene.mark().exists(), "the bytes are on their way: not a failure");
    assert!(scene.key_new(500).is_none(), "and no child, no key");
}

#[test]
fn it_dies_before_passing_the_bytes_on() {
    let scene = Scene::new("die-before", Some(UUID));
    let r = faulty(&scene, "after-read:die", b"pw");
    assert!(r.out.is_empty() && r.code != Some(0));
    assert!(scene.mark().exists() && scene.child_pid().is_none());
}

#[test]
fn it_dies_after_passing_the_bytes_on() {
    let scene = Scene::new("die-after", Some(UUID));
    let r = faulty(&scene, "after-pass:die", b"pw");
    assert_eq!(r.out, b"pw");
    assert!(scene.mark().exists(), "it did not say it was done");
    assert!(scene.key_new(500).is_none());
}

#[test]
fn the_child_dies_at_each_point_and_the_bytes_were_passed_all_the_same() {
    for point in ["child-start", "child-derive", "child-write"] {
        let scene = Scene::new(&format!("child-{point}"), Some(UUID));
        let r = faulty(&scene, &format!("{point}:die"), b"pw");
        assert_eq!((r.out.as_slice(), r.code), (&b"pw"[..], Some(0)), "{point}");
        assert!(!scene.mark().exists(), "{point}: the part of boot-key was done");
        assert!(scene.key_new(1500).is_none(), "{point}: no key, and no half of one that looks like one");
    }
}

#[test]
fn a_child_that_hangs_is_found_by_its_pid_file_and_can_be_ended() {
    for point in ["child-start", "child-derive", "child-write"] {
        let scene = Scene::new(&format!("child-hang-{point}"), Some(UUID));
        let r = faulty(&scene, &format!("{point}:hang"), b"pw");
        assert_eq!(r.out, b"pw", "{point}: the pipe is free all the same");
        std::thread::sleep(std::time::Duration::from_millis(300));
        if let Some(pid) = scene.child_pid() {
            assert!(alive(pid), "{point}: it hangs");
            unsafe { libc::kill(pid, libc::SIGKILL) };
            assert!(wait_gone(pid, 2000), "{point}: and ends");
        }
    }
}
