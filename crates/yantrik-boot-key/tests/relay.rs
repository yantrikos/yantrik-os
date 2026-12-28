//! `boot-key -- <prompt>`: what it passes on, what it exits with, and what it takes away.
mod common;
use common::*;

fn relay(scene: &Scene, typed: &[u8], code: i32) -> Run {
    run(scene.command(&scene.prompt(typed, code)))
}

#[test]
fn the_bytes_go_on_exactly_as_the_prompt_printed_them() {
    let long = vec![b'x'; 4000];
    let cases: [&[u8]; 6] = [b"correct horse\n", b"correct horse", b"", &long, "pässwörd ✓".as_bytes(), b"a\0b\xff\r\n"];
    for (i, typed) in cases.iter().enumerate() {
        let scene = Scene::new(&format!("bytes{i}"), Some(UUID));
        let r = relay(&scene, typed, 0);
        assert_eq!(r.out, *typed, "case {i}");
        assert_eq!(r.code, Some(0), "case {i}");
    }
}

#[test]
fn it_exits_with_the_prompts_own_code_and_still_passes_what_it_printed() {
    for code in [1, 3, 127] {
        let scene = Scene::new(&format!("code{code}"), Some(UUID));
        let r = relay(&scene, b"half", code);
        assert_eq!(r.code, Some(code));
        assert_eq!(r.out, b"half");
    }
}

#[test]
fn a_prompt_that_is_not_there_is_the_prompts_failure_not_a_crash() {
    let scene = Scene::new("nosuch", Some(UUID));
    let r = run(scene.command(&["/no/such/prompt".to_string()]));
    assert_eq!(r.code, Some(127), "as a shell says it");
    assert!(!scene.mark().exists(), "the prompt failed: nothing to do with the mark");
}

#[test]
fn the_mark_is_taken_away_when_its_part_is_done() {
    // The bytes were passed on; the prompt failed; nothing was typed.
    for (name, typed, code) in [("passed", &b"pw"[..], 0), ("failed", b"", 1), ("empty", b"", 0)] {
        let scene = Scene::new(&format!("mark-{name}"), Some(UUID));
        assert!(scene.mark().exists());
        relay(&scene, typed, code);
        assert!(!scene.mark().exists(), "{name}");
    }
}

#[test]
fn the_child_makes_the_key_of_what_was_typed_and_nothing_else_is_there() {
    let scene = Scene::new("key", Some(UUID));
    relay(&scene, b"correct horse battery staple", 0);
    let want = format!("{}\n", &*yantrik_boot_key::derive(b"correct horse battery staple", UUID).to_hex());
    assert_eq!(scene.key_new(10_000).as_deref(), Some(want.as_str()));
    use std::os::unix::fs::MetadataExt;
    assert_eq!(std::fs::metadata(scene.run().join("key.new")).unwrap().mode() & 0o7777, 0o600);
}

#[test]
fn a_line_end_is_another_key() {
    let a = Scene::new("lf-a", Some(UUID));
    relay(&a, b"pw", 0);
    let b = Scene::new("lf-b", Some(UUID));
    relay(&b, b"pw\n", 0);
    let (ka, kb) = (a.key_new(10_000).unwrap(), b.key_new(10_000).unwrap());
    assert_ne!(ka, kb);
    assert_eq!(kb, format!("{}\n", &*yantrik_boot_key::derive(b"pw\n", UUID).to_hex()));
}

#[test]
fn no_disk_named_no_key() {
    let scene = Scene::new("nouuid", None);
    let r = relay(&scene, b"pw", 0);
    assert_eq!(r.out, b"pw");
    assert!(scene.key_new(1500).is_none() && scene.child_pid().is_none());
    assert!(!scene.mark().exists());
}

#[test]
fn a_prompt_that_failed_or_nothing_typed_starts_no_child() {
    for (typed, code) in [(&b"pw"[..], 1), (b"", 0)] {
        let scene = Scene::new("nochild", Some(UUID));
        relay(&scene, typed, code);
        assert!(scene.key_new(1500).is_none() && scene.child_pid().is_none(), "{typed:?} {code}");
    }
}

#[test]
fn the_key_is_in_no_argument_no_environment_and_no_output() {
    let scene = Scene::new("hidden", Some(UUID));
    let mut cmd = scene.command(&scene.prompt(b"hunter2hunter2", 0));
    cmd.stderr(std::process::Stdio::piped());
    let child = cmd.spawn().unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.stderr, b"", "nothing is logged");
    let hex = scene.key_new(10_000).unwrap();
    let hex = hex.trim();
    if let Some(pid) = scene.child_pid() {
        for file in ["cmdline", "environ"] {
            let text = std::fs::read(format!("/proc/{pid}/{file}")).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            assert!(!text.contains(hex) && !text.contains("hunter2"), "{file}");
        }
    }
}
