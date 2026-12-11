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
        ("a short password after -p", ran("mysql -u root -p hunter2"), false),
        ("a password attached to -p", ran("mysql -phunter2"), false),
        ("a variable named PW", ran("export PW=abc"), false),
        ("a variable named like a password, any case", ran("db_Password=x make"), false),
        ("a variable named like a token", ran("GITHUB_TOKEN=x git push"), false),
        ("a variable named like a key", ran("export API_KEY=x"), false),
        ("a variable named like a secret", ran("MY_SECRET=x run"), false),
        ("--password given separately", ran("tool --password hunter2"), false),
        ("--token attached", ran("tool --token=abc"), false),
        ("--secret separate", ran("tool --secret s"), false),
        ("--api-key attached", ran("tool --api-key=k"), false),
        ("a port of six digits is not a port", ran("tool -p 123456"), false),
        ("a long packed secret", ran("login 0123456789abcdef0123456789ab"), false),
    ] {
        assert!(!h.record(&r, 1, private), "{why}");
    }
    assert!(h.entries().is_empty());
    assert!(!d.join(FILE).exists(), "nothing was written");
    for ok in ["ls -la", "git commit -m 'fix the parser'", "cd ~/Documents", "echo it's fine", "ssh -p 2222 host", "ssh -p2222 host", "export PATH=/usr/bin:$PATH", "ls -l", "tool --version"] {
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
    assert!(h.entries().iter().all(|e| e.status.is_none()), "a seeded line has not been seen to end, so it is never offered");
    // A second start does not read it again, even when bash's file has grown.
    std::fs::write(&bash, "pwd\n").unwrap();
    assert_eq!(History::load(&d.join("data"), Some(&bash)).entries().len(), 2);
    assert_eq!(std::fs::metadata(d.join("data").join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&d);
}

fn with_status(command: &str, status: Option<i32>) -> Ran {
    Ran { command: command.into(), dir: Some("/p".into()), status, hidden: false }
}

#[test]
fn only_a_command_that_ended_with_status_0_is_kept() {
    let d = fresh("status");
    let mut h = History::load(&d, None);
    for (status, kept) in [(Some(0), true), (Some(1), false), (Some(2), false), (Some(126), false), (Some(127), false), (Some(130), false), (None, false)] {
        assert_eq!(h.record(&with_status("hunter2", status), 1, false), kept, "{status:?}");
    }
    assert_eq!(h.entries().len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_shapes_a_secret_takes_are_not_kept_and_their_harmless_neighbours_are() {
    let d = fresh("shapes");
    let mut h = History::load(&d, None);
    for secret in [
        "curl -u admin:hunter2 https://x",
        "curl --user admin:hunter2 https://x",
        "curl --user=admin:hunter2 https://x",
        "curl https://admin:hunter2@example.com/x",
        "psql postgresql://u:hunter2@db/x",
        "ssh admin:hunter2@host",
        "git clone https://ghp_abcdefghijkl@github.com/o/r",
        "git clone https://oauth2:tok123@gitlab.com/o/r",
        "curl -H 'Authorization: token abc123' https://x",
        "curl -H 'X-Api-Key: s3cr3t' https://x",
        "curl --header 'Cookie: a=b' https://x",
        "curl -H\"Authorization: Basic abc\" https://x",
        "echo hunter2 | sudo -S ls",
        "docker login --password-stdin <<< hunter2",
        "cat <<< hunter2",
        "aws configure set aws_secret_access_key abc",
        "redis-cli --pass hunter2",
        "mysqladmin password hunter2",
        "htpasswd -b f user hunter2",
        "unzip -P hunter2 a.zip",
        "redis-cli -a hunter2",
        "echo -----BEGIN OPENSSH PRIVATE KEY-----",
        "sshpass -p hunter2 ssh host",
        "docker login -p hunter2",
        "openssl enc -passin pass:hunter2",
        "curl -H 'Authorization: Bearer abc' https://x",
    ] {
        assert!(!h.record(&ran(secret), 1, false), "{secret}");
    }
    for fine in [
        "curl https://example.com/x",
        "git clone https://github.com/o/r",
        "git clone git@github.com:o/r.git",
        "ssh user@host",
        "scp a.txt user@host:/tmp/",
        "curl -H 'Accept: text/html' https://x",
        "sudo apt update",
        "man passwd",
        "cat /etc/hosts",
        "echo done",
        "git push origin main",
    ] {
        assert!(h.record(&ran(fine), 1, false), "{fine}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_that_was_wider_ends_0600_and_a_link_in_its_place_is_refused() {
    use std::os::unix::fs::symlink;
    let d = fresh("mode");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(FILE), "").unwrap();
    std::fs::set_permissions(d.join(FILE), std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut h = History::load(&d, None);
    assert!(h.record(&ran("echo a"), 1, false));
    assert_eq!(std::fs::metadata(d.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(d.join(LOCK)).unwrap().permissions().mode() & 0o777, 0o600);
    // A link where the file is: not read, not written through, not followed by a rewrite.
    let elsewhere = d.join("elsewhere");
    std::fs::write(&elsewhere, "{\"command\":\"from the link\"}\n").unwrap();
    std::fs::remove_file(d.join(FILE)).unwrap();
    symlink(&elsewhere, d.join(FILE)).unwrap();
    let mut h = History::load(&d, None);
    assert!(h.entries().is_empty(), "a link is not read");
    assert!(!h.record(&ran("echo b"), 1, false), "a link is not written through");
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "{\"command\":\"from the link\"}\n");
    // The rewrite goes to a file of its own and renames over: the link is replaced, not followed.
    h.rewrite(Vec::new());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "{\"command\":\"from the link\"}\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn two_windows_lose_no_line_and_a_row_with_a_control_character_is_dropped() {
    let d = fresh("two");
    let mut one = History::load(&d, None);
    let mut two = History::load(&d, None);
    assert!(one.record(&ran("echo from one"), 1, false));
    assert!(two.record(&ran("echo from two"), 2, false));
    // One compacts: it re-reads what two wrote first.
    one.rewrite(Vec::new());
    let all: Vec<_> = History::load(&d, None).entries().iter().map(|e| e.command.clone()).collect();
    assert_eq!(all, ["echo from one", "echo from two"]);
    assert_eq!(one.entries().len(), 2);
    // A hand-written row with an escape in it is dropped on load and never written back.
    let mut text = std::fs::read_to_string(d.join(FILE)).unwrap();
    text.push_str("{\"command\":\"echo \\u001b[2Jgone\",\"dir\":\"/\",\"at\":1,\"status\":0}\n");
    std::fs::write(d.join(FILE), text).unwrap();
    let mut three = History::load(&d, None);
    assert_eq!(three.entries().len(), 2);
    three.rewrite(Vec::new());
    assert!(!std::fs::read_to_string(d.join(FILE)).unwrap().contains("gone"));
    assert!(!kept("echo \x1b[2J", false, false));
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
    let h = History::load(&d, None);
    assert_eq!(h.entries().last().unwrap().command, "echo the last");
    assert!(h.entries().len() <= CAP);
    let _ = std::fs::remove_dir_all(&d);
}
