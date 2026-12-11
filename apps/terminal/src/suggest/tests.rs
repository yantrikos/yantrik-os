use super::*;
use crate::history::Entry;

fn e(command: &str, dir: &str, at: u64, status: i32) -> Entry {
    Entry { command: command.into(), dir: dir.into(), at, status: Some(status) }
}

fn specs() -> Specs {
    Specs::load(None)
}

fn run(typed: &str, history: &[Entry], dir: &Path) -> Suggestion {
    suggest(typed, &Context { history, dir, home: Some(dir), specs: &specs(), path_deadline: std::time::Duration::from_secs(5) })
}

fn labels(s: &Suggestion) -> Vec<&str> {
    s.rows.iter().map(|r| r.label.as_str()).collect()
}

fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-suggest-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn an_empty_line_offers_nothing() {
    let h = [e("ls", "/", 1, 0)];
    assert!(run("", &h, Path::new("/")).is_empty());
    assert!(run("   ", &h, Path::new("/")).is_empty());
}

#[test]
fn git_ch_continues_from_history_and_lists_the_subcommands_with_what_they_do() {
    let h = [e("git checkout main", "/r", 5, 0)];
    let s = run("git ch", &h, Path::new("/r"));
    assert_eq!(s.ghost, "eckout main");
    assert_eq!(labels(&s), ["checkout", "cherry-pick", "git checkout main"]);
    assert_eq!(s.rows[0].kind, Kind::Subcommand);
    assert_eq!(s.rows[0].line, "git checkout");
    assert_eq!(s.rows[0].note, "Switch branches or restore working tree files");
    assert_eq!(s.rows[2].kind, Kind::History);
    // With no history the grey is only what every row agrees on.
    assert_eq!(run("git ch", &[], Path::new("/r")).ghost, "e", "checkout and cherry-pick agree on one more letter");
    assert_eq!(run("cargo bu", &[], Path::new("/r")).ghost, "ild");
}

#[test]
fn cargo_t_offers_test_and_tree_and_then_its_flags() {
    let s = run("cargo t", &[], Path::new("/"));
    assert_eq!(labels(&s), ["test", "tree"]);
    assert_eq!(s.rows[0].line, "cargo test");
    let s = run("cargo test --w", &[], Path::new("/"));
    assert_eq!(labels(&s), ["--workspace"]);
    assert_eq!(s.rows[0].kind, Kind::Flag);
    assert_eq!(s.rows[0].line, "cargo test --workspace");
    // A flag already on the line is not offered again, and a chosen subcommand is not offered twice.
    assert!(run("cargo test --workspace --w", &[], Path::new("/")).rows.is_empty());
    assert!(!labels(&run("cargo build t", &[], Path::new("/"))).contains(&"test"));
}

#[test]
fn cd_doc_lists_folders_only_and_a_hidden_one_only_for_a_dot() {
    let d = folder("cd");
    for dir in ["Documents", "Downloads", "Docs old", ".docker"] {
        std::fs::create_dir(d.join(dir)).unwrap();
    }
    std::fs::write(d.join("Doc.txt"), "").unwrap();
    let s = run("cd Doc", &[], &d);
    assert_eq!(labels(&s), ["Docs old/", "Documents/"]);
    assert_eq!(s.rows[0].line, "cd Docs\\ old/");
    assert!(s.rows.iter().all(|r| r.kind == Kind::File && r.note == "folder"));
    assert_eq!(s.ghost, "", "two folders agree on nothing past what is typed");
    assert_eq!(labels(&run("ls .do", &[], &d)), [".docker/"]);
    assert!(run("ls .zzz", &[], &d).rows.is_empty());
    // Files come with `ls`, folders first.
    assert_eq!(labels(&run("ls Do", &[], &d)), ["Docs old/", "Documents/", "Downloads/", "Doc.txt"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_path_with_a_folder_part_is_read_from_that_folder() {
    let d = folder("path");
    std::fs::create_dir_all(d.join("a/b")).unwrap();
    std::fs::write(d.join("a/bar.txt"), "").unwrap();
    assert_eq!(labels(&run("cat a/b", &[], &d)), ["b/", "bar.txt"]);
    assert_eq!(run("cat a/b", &[], &d).rows[0].line, "cat a/b/");
    assert_eq!(labels(&run("cat ~/a/ba", &[], &d)), ["bar.txt"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn history_ranks_here_first_then_recent_and_often() {
    let h = [
        e("make old", "/elsewhere", 1, 0),
        e("make often", "/elsewhere", 2, 0),
        e("make often", "/elsewhere", 3, 0),
        e("make often", "/elsewhere", 4, 0),
        e("make here", "/p", 5, 0),
        e("make new", "/elsewhere", 7, 0),
    ];
    let s = run("make ", &h, Path::new("/p"));
    let all: Vec<&str> = labels(&s);
    assert_eq!(all[0], "make here", "ran here comes first");
    assert!(all.iter().position(|c| *c == "make new") < all.iter().position(|c| *c == "make old"), "newer before older");
    assert!(all.iter().position(|c| *c == "make often") < all.iter().position(|c| *c == "make old"), "often before once");
    assert_eq!(s.ghost, "here");
    // Only its latest run counts for where; a run elsewhere after is not "here".
    let h = [e("make a", "/p", 1, 0), e("make b", "/p", 2, 0), e("make a", "/q", 3, 0)];
    assert_eq!(labels(&run("make ", &h, Path::new("/p")))[0], "make b");
}

#[test]
fn never_more_than_six_rows_and_the_typed_line_is_never_a_row() {
    let h: Vec<Entry> = (0..30).map(|n| e(&format!("echo {n}"), "/", n, 0)).chain([e("echo", "/", 99, 0)]).collect();
    let s = run("echo", &h, Path::new("/"));
    assert!(s.rows.len() <= ROWS);
    assert!(s.rows.iter().all(|r| r.line != "echo"));
}

#[test]
fn a_spec_is_added_with_a_file_and_no_code() {
    let d = folder("spec");
    std::fs::write(
        d.join("mytool.json"),
        r#"{"command":"mytool","subcommands":[{"name":"deploy","about":"Ship it","flags":[{"name":"--dry-run","about":"Only say"}]}]}"#,
    )
    .unwrap();
    std::fs::write(d.join("broken.json"), "{ not json").unwrap();
    // A spec of a shipped tool replaces it.
    std::fs::write(d.join("git.json"), r#"{"command":"git","subcommands":[{"name":"zap","about":"Mine"}]}"#).unwrap();
    let specs = Specs::load(Some(&d));
    let cx = Context { history: &[], dir: &d, home: None, specs: &specs, path_deadline: std::time::Duration::from_secs(5) };
    assert_eq!(suggest("mytool de", &cx).rows[0].line, "mytool deploy");
    assert_eq!(suggest("mytool deploy --d", &cx).rows[0].label, "--dry-run");
    assert_eq!(labels(&suggest("git ", &cx)), ["zap"]);
    assert_eq!(labels(&suggest("cargo bu", &cx)), ["build"], "the others are still there");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_nine_shipped_specs_are_all_there_and_every_subcommand_says_what_it_does() {
    let s = specs();
    assert_eq!(s.commands(), ["apt", "cargo", "docker", "git", "npm", "python", "ssh", "systemctl", "yos"]);
    for (cmd, line) in [("git ", 5), ("cargo ", 5), ("apt ", 5), ("systemctl ", 5), ("docker ", 5), ("npm ", 5), ("yos ", 5)] {
        let r = run(cmd, &[], Path::new("/"));
        assert!(r.rows.len() >= 5.min(line) && r.rows.iter().all(|r| !r.note.is_empty()), "{cmd}");
    }
    assert_eq!(labels(&run("ssh -", &[], Path::new("/")))[0], "-p");
    assert_eq!(labels(&run("python3 -", &[], Path::new("/")))[0], "-m", "python3 is python");
}

#[test]
fn only_a_command_that_worked_is_ever_offered() {
    let seeded = Entry { command: "make seeded".into(), dir: String::new(), at: 0, status: None };
    let h = [e("make failed", "/p", 1, 1), e("make notfound", "/p", 2, 127), seeded, e("make worked", "/p", 4, 0)];
    let s = run("make ", &h, Path::new("/p"));
    assert_eq!(labels(&s), ["make worked"]);
    assert_eq!(s.ghost, "worked");
}

#[test]
fn a_slow_listing_does_not_hold_typing_and_is_dropped() {
    let started = std::time::Instant::now();
    let rows = files::within(std::time::Duration::from_millis(40), || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        vec![(true, "late".to_string())]
    });
    assert!(rows.is_empty());
    assert!(started.elapsed() < std::time::Duration::from_millis(500), "{:?}", started.elapsed());
    // And through `suggest` itself, with a deadline so short nothing is back in time.
    let d = folder("slow");
    std::fs::create_dir(d.join("Documents")).unwrap();
    let cx = Context { history: &[], dir: &d, home: None, specs: &specs(), path_deadline: std::time::Duration::ZERO };
    let found = suggest("ls Doc", &cx);
    assert!(found.rows.len() <= 1, "late rows are dropped, never waited for");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_folder_on_a_network_or_fuse_file_system_is_not_listed() {
    let d = folder("net");
    std::fs::create_dir(d.join("Documents")).unwrap();
    let local = |_: &Path| Some(0xEF53); // ext4
    assert_eq!(files::list(&d, "Doc", false, &local), [(true, "Documents".to_string())]);
    for network in [0x6969, 0x517B, 0xFF534D42, 0xFE534D42, 0x65735546, 0x0187, 0x01021997] {
        assert!(files::list(&d, "Doc", false, &|_| Some(network)).is_empty(), "{network:#x}");
    }
    assert!(files::list(&d, "Doc", false, &|_| None).is_empty(), "a file system that does not answer is not listed");
    // A folder on this machine's own disk is not mistaken for one.
    assert!(!files::is_network_type(super::files_f_type_of_for_tests(&d).unwrap()));
    let _ = std::fs::remove_dir_all(&d);
}
