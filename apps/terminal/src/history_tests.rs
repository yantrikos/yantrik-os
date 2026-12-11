use super::*;
use std::os::unix::fs::PermissionsExt;

fn ran(command: &str) -> Ran {
    Ran { command: command.into(), dir: Some("/home/a".into()), status: Some(0), hidden: false }
}

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_command_is_kept_with_where_when_and_how_it_ended_in_a_private_file() {
    let d = fresh("kept");
    let mut h = History::load(&d, None);
    assert!(h.record(&ran("cargo test"), 100, false));
    let again = History::load(&d, None);
    assert_eq!(again.entries(), [Entry { command: "cargo test".into(), dir: "/home/a".into(), at: 100, status: Some(0) }]);
    assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_not_kept() {
    let d = fresh("not");
    let mut h = History::load(&d, None);
    let mut at_a_password = ran("hunter2");
    at_a_password.hidden = true;
    for (why, r, private) in [
        ("a leading space is bash's own 'do not remember'", ran(" ls"), false),
        ("a line at a password prompt", at_a_password, false),
        ("Private mode", ran("ls"), true),
        ("an empty line", ran("  "), false),
        ("a command over several lines", ran("echo a\n> b"), false),
        ("a token", ran("curl -H 'Authorization: Bearer abc.def' https://x"), false),
        ("a token in an assignment", ran("export KEY=ghp_abcdefghijkl"), false),
        ("a protected file", ran("cat ~/.ssh/id_rsa"), false),
        ("a file the OS hides from a Mind", ran("cp tokens.json /tmp"), false),
        ("a long packed secret", ran("login 0123456789abcdef0123456789ab"), false),
    ] {
        assert!(!h.record(&r, 1, private), "{why}");
    }
    assert!(h.entries().is_empty());
    assert!(!d.join(FILE).exists(), "nothing was written");
    for ok in ["ls -la", "git commit -m 'fix the parser'", "cd ~/Documents", "echo it's fine"] {
        assert!(h.record(&ran(ok), 1, false), "{ok}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_cap_holds_and_the_file_is_cut_down_to_it() {
    let d = fresh("cap");
    let mut h = History::load(&d, None);
    for n in 0..(CAP + SLACK + 5) {
        h.record(&ran(&format!("echo {n}")), n as u64, false);
    }
    assert_eq!(h.entries().len(), CAP);
    assert_eq!(h.entries().last().unwrap().command, format!("echo {}", CAP + SLACK + 4));
    let lines = std::fs::read_to_string(d.join(FILE)).unwrap().lines().count();
    assert!(lines <= CAP + SLACK, "{lines}");
    assert_eq!(History::load(&d, None).entries().len(), CAP);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn bashs_own_file_seeds_once_under_the_same_rules() {
    let d = fresh("seed");
    std::fs::create_dir_all(&d).unwrap();
    let bash = d.join("bash_history");
    std::fs::write(&bash, "#1700000000\nls\n#1700000001\n ls hidden\ncat ~/.aws/credentials\ngit status\n").unwrap();
    let h = History::load(&d.join("data"), Some(&bash));
    let seeded: Vec<_> = h.entries().iter().map(|e| (e.command.as_str(), e.at)).collect();
    assert_eq!(seeded, [("ls", 1700000000), ("git status", 1700000001)]);
    // A second start does not read it again, even when bash's file has grown.
    std::fs::write(&bash, "pwd\n").unwrap();
    assert_eq!(History::load(&d.join("data"), Some(&bash)).entries().len(), 2);
    assert_eq!(std::fs::metadata(d.join("data").join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&d);
}
