use super::*;
use crate::history::Entry;
use mounts::Mounts;
use std::path::PathBuf;

fn e(command: &str, dir: &str, at: u64, status: i32) -> Entry {
    Entry { command: command.into(), dir: dir.into(), at, status: Some(status) }
}

fn specs() -> Specs {
    Specs::load(None)
}

/// What a worker would list for `typed`, with the folder taken to be on a local disk.
fn paths_for(typed: &str, dir: &Path, specs: &Specs) -> Vec<Row> {
    let mounts = mounts::Mounts::of(&[("/", "ext4")]);
    path_query(typed, specs)
        .and_then(|q| files::base_of(&q, dir, Some(dir)).and_then(|b| mounts::resolve_local(&b, &mounts, &mut |_| true)).map(|real| files::rows(&q, &real)))
        .unwrap_or_default()
}

fn run(typed: &str, history: &[Entry], dir: &Path) -> Suggestion {
    let specs = specs();
    suggest(typed, &Context { history, dir, specs: &specs, paths: &paths_for(typed, dir, &specs) })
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
    let cx = Context { history: &[], dir: &d, specs: &specs, paths: &[] };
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

fn leaked() -> &'static listing::InFlight {
    Box::leak(Box::default())
}

fn query(typed: &str) -> PathQuery {
    path_query(typed, &specs()).unwrap()
}

#[test]
fn starting_a_listing_returns_at_once_and_the_rows_come_later() {
    let d = folder("later");
    std::fs::create_dir(d.join("Documents")).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let started = std::time::Instant::now();
    // The mount table is slow to come: nothing on the calling thread waits for it.
    let table = Mounts::of(&[("/", "ext4")]);
    listing::start_in(
        leaked(),
        query("ls Doc"),
        d.clone(),
        None,
        move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            table
        },
        move |rows| {
            let _ = send.send(rows);
        },
    );
    assert!(started.elapsed() < std::time::Duration::from_millis(100), "{:?}", started.elapsed());
    assert!(receive.try_recv().is_err(), "the rows were not there yet");
    let rows = receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Documents/"]);
    // And they join what was already offered, for the same text.
    let specs = specs();
    let s = suggest("ls Doc", &Context { history: &[], dir: &d, specs: &specs, paths: &rows });
    assert_eq!(labels(&s), ["Documents/"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_hung_mount_refuses_only_itself_from_the_first_key_with_the_production_numbers() {
    // Eight listings that hang before they name anything, started together.
    let flight: &'static listing::InFlight = leaked();
    let d = folder("hung");
    std::fs::create_dir(d.join("Documents")).unwrap();
    for _ in 0..8 {
        listing::start_in(
            flight,
            query("ls Doc"),
            d.clone(),
            None,
            || {
                std::thread::sleep(std::time::Duration::from_secs(20));
                Mounts::default()
            },
            |_| {},
        );
    }
    assert_eq!(flight.count(), 8);
    // A folder on another mount still gets its rows.
    let (send, receive) = std::sync::mpsc::channel();
    let table = Mounts::of(&[("/", "ext4")]);
    listing::start_in(flight, query("ls Doc"), d.clone(), None, move || table, move |rows| {
        let _ = send.send(rows);
    });
    let rows = receive.recv_timeout(std::time::Duration::from_secs(5)).expect("rows, though eight listings hang");
    assert_eq!(labels(&Suggestion { ghost: String::new(), rows }), ["Documents/"]);
    // Two named on one mount: a third is refused there at once, whatever their age, and not elsewhere.
    let flight = listing::InFlight::default();
    let (one, two, three, other) = (flight.start().unwrap(), flight.start().unwrap(), flight.start().unwrap(), flight.start().unwrap());
    assert!(one.on(Path::new("/mnt/a")) && two.on(Path::new("/mnt/a")));
    assert!(!three.on(Path::new("/mnt/a")), "the mount is taken");
    assert!(three.on(Path::new("/mnt/b")), "another mount is not");
    assert!(other.on(Path::new("/")));
    assert!(one.on(Path::new("/mnt/a")), "naming it again is no new listing on it");
    drop(two);
    assert!(three.on(Path::new("/mnt/a")), "a place frees when a listing ends");
    // The last stop: the threads in flight, named or not.
    let held: Vec<_> = std::iter::from_fn(|| flight.start()).collect();
    assert_eq!(flight.count(), listing::IN_FLIGHT_MOST);
    assert!(flight.start().is_none());
    drop(held);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_listing_is_on_one_mount_at_a_time_named_where_it_really_is() {
    use std::os::unix::fs::symlink;
    let d = folder("physical");
    std::fs::create_dir_all(d.join("hung/Doc")).unwrap();
    std::fs::create_dir_all(d.join("a")).unwrap();
    std::fs::create_dir(d.join("Documents")).unwrap();
    symlink("../hung", d.join("a/up")).unwrap();
    symlink(d.join("hung"), d.join("usb")).unwrap();
    let hung = d.join("hung");
    let table = || Mounts::of(&[("/", "ext4"), (hung.to_str().unwrap(), "ext4")]);
    let flight: &'static listing::InFlight = leaked();
    // Two listings reached `hung` through a link from `/` and hang there: they hold `hung` and not `/`.
    let (one, two) = (flight.start().unwrap(), flight.start().unwrap());
    for t in [&one, &two] {
        assert!(t.on(Path::new("/")));
        assert!(t.on(&hung));
    }
    let (three, four, five) = (flight.start().unwrap(), flight.start().unwrap(), flight.start().unwrap());
    assert!(three.on(Path::new("/")) && four.on(Path::new("/")), "`/` is free: the two are on `hung` only");
    assert!(!five.on(&hung), "and `hung` is taken");
    drop((three, four, five));
    // Through `start_in`, every way of getting into `hung` is refused, and `/` still lists.
    let rows = |typed: &str| {
        let (send, receive) = std::sync::mpsc::channel();
        let t = table();
        listing::start_in(flight, query(typed), d.clone(), None, move || t, move |rows| {
            let _ = send.send(rows);
        });
        receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
    };
    for typed in ["ls hung/Doc", "ls a/../hung/Doc", "ls a/up/Doc", "ls usb/Doc"] {
        assert!(rows(typed).is_empty(), "{typed}");
    }
    assert_eq!(rows("ls Doc").iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Documents/"], "`/` is free");
    drop((one, two));
    assert_eq!(rows("ls hung/Do").iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Doc/"], "and `hung` is free once they end");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn every_step_of_the_walk_is_named_before_anything_is_asked_of_it() {
    use std::os::unix::fs::symlink;
    let d = folder("reach");
    std::fs::create_dir_all(d.join("far/in")).unwrap();
    std::fs::create_dir_all(d.join("a")).unwrap();
    symlink(d.join("far"), d.join("hop")).unwrap();
    symlink("../far", d.join("a/up")).unwrap();
    let far = d.join("far");
    let table = Mounts::of(&[("/", "ext4"), (far.to_str().unwrap(), "ext4")]);
    let walk = |path: PathBuf| {
        let mut named: Vec<PathBuf> = Vec::new();
        let real = mounts::resolve_local(&path, &table, &mut |point| {
            named.push(point.to_path_buf());
            true
        });
        (real, named)
    };
    // An absolute link: `far` is named when the walk first stands in it, and the end of the walk too.
    let (real, named) = walk(d.join("hop/in"));
    assert_eq!(real, Some(far.join("in")));
    assert!(named.iter().any(|m| m == &far), "{named:?}");
    assert_eq!(named.first().map(PathBuf::as_path), Some(Path::new("/")), "`/` first: the walk starts there");
    // A relative link and a `..`: named by where they really are.
    for path in [d.join("a/up/in"), d.join("a/../far/in")] {
        let (real, named) = walk(path.clone());
        assert_eq!(real, Some(far.join("in")), "{path:?}");
        assert!(named.iter().any(|m| m == &far), "{path:?} {named:?}");
    }
    // Leaving a mount by `..` names the place it leaves to before the folder is read.
    let (real, named) = walk(d.join("far/.."));
    assert_eq!(real, Some(d.clone()));
    assert_eq!(named.last().map(PathBuf::as_path), Some(Path::new("/")));
    // Refused at any step: the walk stops there.
    assert!(mounts::resolve_local(&d.join("hop"), &table, &mut |p| p != far).is_none());
    assert!(mounts::resolve_local(&d.join("a/up"), &table, &mut |p| p != far).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn only_a_type_on_the_local_list_is_listed_and_the_mount_table_places_a_folder() {
    let d = folder("local");
    std::fs::create_dir(d.join("Documents")).unwrap();
    let on = |t: &str| Mounts::of(&[("/", "ext4"), (d.to_str().unwrap(), t)]);
    for local in ["ext4", "btrfs", "xfs", "tmpfs", "overlay", "vfat", "zfs", "exfat", "squashfs", "ramfs", "rootfs", "erofs"] {
        assert!(mounts::resolve_local(&d.join("Documents"), &on(local), &mut |_| true).is_some(), "{local}");
    }
    for refused in ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs", "fuseblk", "fuse", "autofs", "9p", "virtiofs", "vboxsf", "lustre", "gpfs", "beegfs", "weirdfs", ""] {
        assert!(mounts::resolve_local(&d.join("Documents"), &on(refused), &mut |_| true).is_none(), "{refused:?}");
    }
    assert!(mounts::resolve_local(&d.join("Documents"), &Mounts::default(), &mut |_| true).is_none(), "no table, nothing listed");
    let parsed = Mounts::parse(
        "22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n40 22 0:35 / /mnt/my\\040nas rw - nfs4 srv:/x rw\n41 22 0:36 / /net rw - autofs systemd-1 rw\n",
    );
    assert!(parsed.local(Path::new("/home/a")));
    assert!(!parsed.local(Path::new("/mnt/my nas/docs")), "the escaped space is a space");
    assert!(!parsed.local(Path::new("/net/host/share")));
    assert_eq!(parsed.holder(Path::new("/home/a")).unwrap().1, "ext4");
    // A byte that is not UTF-8 does not empty the table.
    let odd = Mounts::parse(&String::from_utf8_lossy(b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n23 22 0:1 / /mnt/\xff rw - ext4 x rw\n"));
    assert!(odd.local(Path::new("/home/a")));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_link_is_refused_where_it_points_and_is_never_followed_by_the_listing() {
    use std::os::unix::fs::symlink;
    let d = folder("links");
    std::fs::create_dir_all(d.join("share/deep")).unwrap();
    std::fs::create_dir(d.join("Documents")).unwrap();
    symlink(d.join("share"), d.join("nas")).unwrap();
    symlink("Documents", d.join("docs")).unwrap();
    symlink(d.join("nas"), d.join("hop")).unwrap();
    // `share` is a network mount; the links sit on the local disk.
    let mounts = Mounts::of(&[("/", "ext4"), (d.join("share").to_str().unwrap(), "nfs")]);
    assert!(mounts::resolve_local(&d.join("nas"), &mounts, &mut |_| true).is_none(), "a link to a network mount");
    assert!(mounts::resolve_local(&d.join("hop/deep"), &mounts, &mut |_| true).is_none(), "a link to a link to it");
    assert!(mounts::resolve_local(&d.join("share/deep"), &mounts, &mut |_| true).is_none());
    assert_eq!(mounts::resolve_local(&d.join("docs"), &mounts, &mut |_| true), Some(d.join("Documents")), "a relative link to a local folder is followed by hand");
    assert!(mounts::resolve_local(&d.join("Documents/../share"), &mounts, &mut |_| true).is_none(), "`..` does not get around it");
    assert!(mounts::resolve_local(&d.join("nothing"), &mounts, &mut |_| true).is_none());
    // An entry that is a link is shown as one, with no `/`, and `cd` is not offered it.
    let local = Mounts::of(&[("/", "ext4")]);
    let real = mounts::resolve_local(&d, &local, &mut |_| true).unwrap();
    let q = query("ls n");
    let rows = files::rows(&q, &real);
    assert_eq!((rows[0].label.as_str(), rows[0].note.as_str()), ("nas", "link"));
    assert!(files::rows(&query("cd n"), &real).is_empty(), "a link is not known to be a folder");
    let _ = std::fs::remove_dir_all(&d);
}

/// A name that holds shell syntax is offered escaped the way bash's own completion writes it, so
/// taking the row and running `ls` on it names that file and nothing else.
#[test]
fn a_file_with_shell_syntax_in_its_name_is_offered_escaped_and_names_only_that_file() {
    let d = std::env::temp_dir().join(format!("yantrik-escape-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let names = ["a;curl x|sh", "b$(touch pwned)", "c`id`", "d&b", "e'q\"d", "f<o>p", "g(a)*?[b]#~!{c}\\z", "h d"];
    for n in names {
        std::fs::write(d.join(n), "").unwrap();
    }
    let mut seen = 0;
    for n in names {
        let typed = format!("ls {}", &n[..1]);
        let rows = paths_for(&typed, &d, &Specs::load(None));
        assert_eq!(rows.len(), 1, "{typed}");
        let out = std::process::Command::new("bash").arg("-c").arg(format!("ls -1 {}", &rows[0].line["ls ".len()..])).current_dir(&d).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end_matches('\n'), n, "{}", rows[0].line);
        seen += 1;
    }
    assert_eq!(seen, names.len());
    assert!(!d.join("pwned").exists());
    let _ = std::fs::remove_dir_all(&d);
}
