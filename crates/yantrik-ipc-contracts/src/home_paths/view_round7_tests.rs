//! Round 7 of #1265: what the two security reads of `6b827a46` found and the decision asked for, one
//! test (or more) per item. The ones that need a live `bwrap` return without one; they run on the
//! project runner.

use super::tests::{home, in_view, plant, run_sealed};
use super::*;
use crate::home_paths::held::{open_beneath, Held};
use crate::home_paths::view_places::{secrets_in, toolchain_words_with};
use std::os::unix::fs::symlink;
use std::time::Duration;

fn has(words: &[String], flag: &str, to: &Path) -> bool {
    words.windows(3).any(|w| w[0] == flag && Path::new(&w[2]) == to)
}

/// The tests here that read a child's descriptors, and the one that leaks a descriptor without
/// close-on-exec on purpose, run one at a time: a child started while that leak is open inherits it
/// (fd 30, `/etc/passwd`) and fails a baseline it never belonged to.
static DESCRIPTORS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    DESCRIPTORS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 1. A `reach` place is bound from a descriptor, and a place with a link anywhere on its way cannot
/// be opened.
#[test]
fn a_reach_place_is_bound_from_a_descriptor_opened_without_following_a_link() {
    let (top, home) = home();
    plant(&home, ".ssh/id");
    let (words, held) = view_args(&home, &home, &[home.join(".ssh")]).unwrap();
    assert_eq!(held.len(), 1);
    let n = held.numbers()[0];
    assert!(n >= 64, "above the numbers a door uses: {n}");
    assert!(words.windows(3).any(|w| w[0] == "--ro-bind-fd" && w[1] == n.to_string() && Path::new(&w[2]) == home.join(".ssh")), "{words:?}");
    assert!(!words.iter().any(|w| w == "--ro-bind"), "nothing is bound by its path: {words:?}");
    // A link in the middle of the way, and one at the end.
    plant(&home, "real/inner/f");
    symlink(home.join("real"), home.join(".cfg")).unwrap();
    symlink(home.join(".ssh"), home.join(".end")).unwrap();
    for through in [home.join(".cfg/inner"), home.join(".cfg"), home.join(".end")] {
        assert!(open_beneath(&home, &through).is_err(), "{} was opened", through.display());
    }
    assert!(open_beneath(&home, &home.join("real/inner/f")).is_ok());
    assert!(open_beneath(&home, Path::new("/etc/passwd")).is_err(), "only beneath the home");
    // A place replaced by a link after the card is refused when it is opened.
    let checked = reach_list(&home, &["~/.ssh".to_string()]).unwrap();
    std::fs::rename(home.join(".ssh"), home.join("moved")).unwrap();
    symlink(home.join("moved"), home.join(".ssh")).unwrap();
    assert!(view_args(&home, &home, &checked).is_err());
    let _ = std::fs::remove_dir_all(top);
}

/// 1. The held descriptors survive the exec of a door's child and nothing else does.
#[test]
fn the_doors_helper_keeps_the_held_descriptors_and_closes_every_other_one() {
    let _one = one_at_a_time();
    use std::os::fd::AsRawFd;
    let (top, home) = home();
    plant(&home, ".ssh/id");
    let (_, held) = view_args(&home, &home, &[home.join(".ssh")]).unwrap();
    let kept = held.numbers()[0];
    // A descriptor that a library left open without close-on-exec.
    let leaked = std::fs::File::open("/etc/passwd").unwrap();
    // Without close-on-exec (`F_DUPFD` does not set it), at a number the shell's own reads do not use.
    let leaked = unsafe { libc::fcntl(leaked.as_raw_fd(), libc::F_DUPFD, 30) };
    assert!(leaked >= 30);
    let script = format!("for f in /proc/$$/fd/*; do n=${{f##*/}}; echo fd:$n; done; [ -e /proc/$$/fd/{kept} ] && echo held:yes");
    let out = run_sealed("/bin/sh".into(), vec!["-c".into(), script], held, &home).expect("a shell");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("held:yes"), "{text}");
    let open: Vec<i32> = text.lines().filter_map(|l| l.strip_prefix("fd:")).filter_map(|n| n.parse().ok()).collect();
    assert!(!open.contains(&leaked), "a descriptor left open reached the child: {open:?}");
    assert!(open.iter().all(|&n| n <= 3 || n == kept), "only the standard three (and the shell's own read of the listing) and the held one: {open:?}");
    unsafe { libc::close(leaked) };
    let _ = std::fs::remove_dir_all(top);
}

/// 1, with a live `bwrap`: the held place is read (not written) in the view, and the command does not
/// hold a descriptor of it.
#[test]
fn the_real_view_binds_the_held_place_and_leaves_the_command_no_descriptor_of_it() {
    let _one = one_at_a_time();
    let Some(_) = super::super::workshops::find_bwrap() else { return super::super::workshops::skip_live_test("no bwrap") };
    let (top, home) = home();
    plant(&home, ".ssh/canary-1265");
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    let cwd = home.join("Documents");
    // A control command first: started as the harness starts processes (`run_sealed`, this parent), without
    // the code under test. What it inherits is the runner's own (CI's bash or harness), named by type and
    // device:inode. The real command may hold those objects and nothing else above the standard three.
    let base = run_sealed("/bin/bash".into(), vec!["-c".into(), fd_script("echo; ")], Held::default(), &cwd).expect("a bash");
    let baseline = baseline_objects(&String::from_utf8_lossy(&base.stdout));
    let cmd = fd_script("cat ../.ssh/canary-1265; echo; ");
    let (program, args, held) = super::super::workshops::outside_command(&home, &cwd, &[home.join(".ssh")], "/bin/bash", &["-c".into(), cmd.into()]).unwrap();
    let Some(out) = run_sealed(program, args, held, &cwd) else { return super::super::workshops::skip_live_test("the program did not start") };
    if String::from_utf8_lossy(&out.stderr).contains("bwrap:") {
        return super::super::workshops::skip_live_test(&String::from_utf8_lossy(&out.stderr));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("canary-1265"), "{text} {:?}", out.stderr);
    let seen = fd_report(&text);
    assert_eq!(seen.iter().filter(|(_, k)| *k == "std").map(|(n, _)| *n).collect::<Vec<_>>(), [0, 1, 2], "the command has its standard three: {text}");
    assert!(!seen.iter().any(|(_, k)| *k == "held"), "the command holds a descriptor of the held place: {text}");
    // Nothing the code opened reaches the command: above the standard three there is the shell's own
    // listing, a descriptor already gone, or an object the control command inherited too. The held place
    // was `-ef` checked above and stays strict.
    let strays = strays(&text, &baseline);
    assert!(strays.is_empty(), "a descriptor of something else reached the command: {strays:?} in {text}");
    let _ = std::fs::remove_dir_all(top);
}

/// A shell script that names every descriptor of its shell after `prefix`: `n:std`, `n:gone`, `n:held`
/// (`-ef ../.ssh`), `n:listing` (the shell's own read of `/proc/<pid>/fd`) or `n:other=TYPE^DEV:INO^LINK`.
/// One that closes between the look and `stat` has no object any more: gone, not nameless (CI, 27 December: "3:^").
fn fd_script(prefix: &str) -> String {
    format!("{prefix}for f in /proc/$$/fd/*; do n=${{f##*/}}; if [ $n -le 2 ]; then echo $n:std; elif [ ! -e $f ]; then echo $n:gone; elif [ $f -ef ../.ssh ]; then echo $n:held; elif [ $f -ef /proc/$$/fd ]; then echo $n:listing; else o=$(stat -L -c '%F %d:%i' $f 2>/dev/null | tr -c '[:graph:]' _); if [ -n \"$o\" ]; then echo $n:other=$o^$(readlink $f | tr -c '[:graph:]' _); else echo $n:gone; fi; fi; done | tr '\\n' ' '")
}

/// The `(n, kind)` pairs of a script's output; the first line is the command's own output.
fn fd_report(text: &str) -> Vec<(i32, &str)> {
    text.lines().skip(1).flat_map(str::split_whitespace).filter_map(|t| t.split_once(':')).filter_map(|(n, k)| Some((n.parse().ok()?, k))).collect()
}

/// The objects (type and device:inode) of the descriptors above the standard three that a control
/// command inherited: the runner's own.
fn baseline_objects(text: &str) -> Vec<String> {
    fd_report(text).into_iter().filter_map(|(_, k)| k.strip_prefix("other=")).map(|o| o.split('^').next().unwrap_or("").to_string()).collect()
}

/// The descriptors above the standard three that are neither the shell's own listing, gone, nor an
/// object of the baseline: any socket, pipe or file the baseline did not have, and the held place.
fn strays(text: &str, baseline: &[String]) -> Vec<String> {
    let seen = fd_report(text);
    let mut out: Vec<String> = seen.iter().filter(|(_, k)| *k == "held").map(|(n, _)| format!("{n}:held")).collect();
    out.extend(seen.iter().filter_map(|(n, k)| Some((n, k.strip_prefix("other=")?))).filter(|(_, o)| !baseline.iter().any(|b| b == o.split('^').next().unwrap_or(""))).map(|(n, o)| format!("{n}:{o}")));
    out
}

#[test]
fn the_classifier_names_a_descriptor_by_its_object_against_the_baseline() {
    let base = "x\n3:other=pipe_0:123^pipe:[123] 4:other=socket_0:77^socket:[77] 5:listing 6:gone 0:std ";
    let baseline = baseline_objects(base);
    assert_eq!(baseline, ["pipe_0:123", "socket_0:77"]);
    assert!(strays(base, &baseline).is_empty(), "the runner's own");
    assert!(strays("x\n9:other=socket_0:77^socket:[77] ", &baseline).is_empty(), "the same object at another number");
    assert_eq!(strays("x\n7:other=socket_0:78^socket:[78] ", &baseline).len(), 1, "another socket");
    assert_eq!(strays("x\n7:other=pipe_0:124^pipe:[124] ", &baseline).len(), 1, "another pipe");
    assert_eq!(strays("x\n7:other=regular_file_0:5^/etc/passwd ", &baseline).len(), 1, "a file");
    assert_eq!(strays("x\n7:other=socket_0:123^socket:[123] ", &baseline).len(), 1, "same inode, other type");
    assert_eq!(strays("x\n8:held ", &baseline).len(), 1, "the held place stays strict");
}

/// A socket the code opened without close-on-exec is caught: a child that inherits one holds an object the
/// baseline lacks, and the check fails with it present.
#[test]
fn a_leaked_socket_is_a_stray_against_the_baseline() {
    let _one = one_at_a_time();
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    let (top, home) = home();
    let run = |leak: Option<i32>| {
        let mut c = std::process::Command::new("/bin/bash");
        c.args(["-c", &fd_script("echo; ")]).current_dir(&home);
        // SAFETY: only `fcntl`, which is async-signal-safe: it clears close-on-exec on the leaked descriptor.
        unsafe {
            c.pre_exec(move || {
                if let Some(fd) = leak {
                    libc::fcntl(fd, libc::F_SETFD, 0);
                }
                Ok(())
            })
        };
        String::from_utf8_lossy(&c.output().expect("a bash").stdout).into_owned()
    };
    let baseline = baseline_objects(&run(None));
    let mut sv = [0; 2];
    assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) }, 0);
    let (a, b) = unsafe { (OwnedFd::from_raw_fd(sv[0]), OwnedFd::from_raw_fd(sv[1])) };
    assert!(strays(&run(None), &baseline).is_empty(), "a close-on-exec socket does not reach the child");
    let found = strays(&run(Some(a.as_raw_fd())), &baseline);
    assert_eq!(found.len(), 1, "the leaked socket is caught: {found:?}");
    assert!(found[0].contains("socket"), "{found:?}");
    drop(b);
    let _ = std::fs::remove_dir_all(top);
}

/// 1. A `reach` inside a visible folder is refused with the sentence, and one under hidden folders is not.
#[test]
fn a_reach_place_inside_a_shown_entry_is_refused_with_the_sentence() {
    let (top, home) = home();
    plant(&home, "Documents/notes/a");
    plant(&home, ".cargo/registry/x");
    for at in ["Documents", "Documents/notes", "Documents/notes/a"] {
        let why = reach_place(&home, &home.join(at)).unwrap_err();
        assert!(why.contains("it is already visible to the command"), "{at}: {why}");
    }
    assert!(reach_place(&home, &home.join(".cargo/registry")).is_ok());
    let _ = std::fs::remove_dir_all(top);
}

/// 2. A link at a masked place is refused with a sentence naming it, whether it resolves or dangles,
/// and a real folder there is left out.
#[test]
fn a_link_at_a_masked_place_stops_the_command_with_a_sentence_naming_it() {
    let (top, home) = home();
    plant(&home, "Pictures/Holiday/a.png");
    plant(&home, "elsewhere/shot.png");
    for (name, target) in [("resolves", home.join("elsewhere")), ("dangles", home.join("nowhere"))] {
        let link = home.join("Pictures/Screenshots");
        let _ = std::fs::remove_file(&link);
        symlink(&target, &link).unwrap();
        let why = view_args(&home, &home, &[]).unwrap_err();
        assert!(why.contains("Pictures/Screenshots") && why.contains("is a link") && why.contains("Nothing was run"), "{name}: {why}");
        // Also where the folder is spelled in lower case.
        std::fs::remove_file(&link).unwrap();
        symlink(&target, home.join("Pictures/screenshots")).unwrap();
        assert!(view_args(&home, &home, &[]).is_err(), "{name}, lower case");
        std::fs::remove_file(home.join("Pictures/screenshots")).unwrap();
    }
    plant(&home, "Videos/Recordings/r.mkv");
    std::fs::remove_dir_all(home.join("Videos/Recordings")).unwrap();
    symlink(home.join("elsewhere"), home.join("Videos/Recordings")).unwrap();
    assert!(view_args(&home, &home, &[]).unwrap_err().contains("Videos/Recordings"));
    std::fs::remove_file(home.join("Videos/Recordings")).unwrap();
    assert!(view_args(&home, &home, &[]).is_ok(), "no link, no refusal");
    let _ = std::fs::remove_dir_all(top);
}

/// 3. `alias.*` is dropped entirely, and the allow list keeps only plain-value keys.
#[test]
fn alias_settings_are_not_carried_and_the_environment_is_scrubbed() {
    let (top, home) = home();
    std::fs::write(
        home.join(".gitconfig"),
        "[alias]\n\tco = checkout\n\tsneaky = -c credential.helper=x status\n\tremote = push https://u:tok@host/r\n[user]\n\tname = Ann\n",
    )
    .unwrap();
    let words = view_args(&home, &home, &[]).unwrap().0;
    let all = words.join("\n");
    for never in ["alias", "checkout", "sneaky", "tok@host", "credential.helper"] {
        assert!(!all.contains(never), "{never} is in the view: {words:?}");
    }
    assert!(words.windows(3).any(|w| w[0] == "--setenv" && w[1] == "GIT_CONFIG_VALUE_0" && w[2] == "Ann"));
    // The environment is cleared by `outside_command` (`view_env`), not listed away here: the view's
    // words only set git's shown settings, and no `--unsetenv` is left.
    assert!(!words.iter().any(|w| w == "--unsetenv"), "no deny list");
    let _ = std::fs::remove_dir_all(top);
}

/// 4. `outside_command` itself compares the home it is given with the account's.
#[test]
fn outside_command_refuses_a_home_that_is_not_the_accounts() {
    let (top, home) = home();
    let (top2, other) = home_again();
    // The account of this test is `home`: `other` is refused before anything else is looked at.
    account_home_for_tests(Some(home.clone()));
    let why = super::super::workshops::outside_command(&other, &other, &[], "/bin/true", &[]).unwrap_err();
    assert!(why.contains("not this account's home"), "{why}");
    match super::super::workshops::outside_command(&home, &home, &[], "/bin/true", &[]) {
        Ok(_) => {}
        Err(e) => assert!(e.contains("nothing was run"), "no bwrap here, and nothing else: {e}"),
    }
    let _ = std::fs::remove_dir_all(top);
    let _ = std::fs::remove_dir_all(top2);
}

fn home_again() -> (PathBuf, PathBuf) {
    let keep = account_home().ok();
    let made = home();
    account_home_for_tests(keep);
    made
}

/// 4. The judgments use the account's home, not `$HOME`: a protected place moved behind a link under
/// the account's home is protected where it is, whatever the environment says.
#[test]
fn the_judgments_use_the_given_home_not_the_environment() {
    let (top, home) = home();
    plant(&home, "dotfiles/kube/config");
    symlink(home.join("dotfiles/kube"), home.join(".kube")).unwrap();
    let inside = home.join("dotfiles/kube");
    // `HOME` in this process is not this test's home.
    assert!(std::env::var_os("HOME").is_none_or(|h| Path::new(&h) != home));
    assert!(is_protected_in(&inside, Some(&home)), "protected where the link leads");
    let why = view_args(&home, &inside, &[]).unwrap_err();
    assert!(why.contains("Nothing was run"), "{why}");
    assert!(view_args(&home, &home.join("dotfiles"), &[]).is_ok());
    let _ = std::fs::remove_dir_all(top);
}

/// 5. A link above a toolchain entry is skipped, as a link at the entry is.
#[test]
fn a_link_above_a_toolchain_entry_is_skipped() {
    let (top, home) = home();
    plant(&home, "dotfiles/cargo/bin/tool");
    symlink(home.join("dotfiles/cargo"), home.join(".cargo")).unwrap();
    plant(&home, "dotfiles/git/ignore");
    std::fs::create_dir_all(home.join(".config")).unwrap();
    symlink(home.join("dotfiles/git"), home.join(".config/git")).unwrap();
    plant(&home, ".local/bin/build-tool");
    let (words, seen) = toolchain_words_with(&home, 50_000, Duration::from_secs(5));
    assert!(!words.iter().any(|w| w.contains(".cargo") || w.contains(".config/git")), "{words:?}");
    assert!(has(&words, "--ro-bind-try", &home.join(".local/bin")), "a plain entry still binds: {words:?}");
    assert_eq!(seen.len(), 1);
    let _ = std::fs::remove_dir_all(top);
}

/// 6. What was seen is looked at again, and a swap for a link is found.
#[test]
fn a_bound_entry_swapped_for_a_link_is_found_when_it_is_looked_at_again() {
    let (top, home) = home();
    plant(&home, ".local/bin/tool");
    let (_, seen) = toolchain_words_with(&home, 50_000, Duration::from_secs(5));
    assert!(seen.iter().all(|s| s.unchanged()));
    std::fs::rename(home.join(".local/bin"), home.join("moved")).unwrap();
    symlink(home.join("moved"), home.join(".local/bin")).unwrap();
    assert!(seen.iter().any(|s| !s.unchanged()), "a link in its place is a change");
    let _ = std::fs::remove_dir_all(top);
}

/// 7. The walk is bounded by time as well as count; the top-only folders are looked at at their top.
#[test]
fn the_toolchain_walk_is_bounded_by_time_and_skips_the_source_trees_but_not_their_top() {
    let (top, home) = home();
    plant(&home, ".cargo/registry/src/index-1/crate-1.0/src/lib.rs");
    plant(&home, ".cargo/registry/src/index-1/crate-1.0/id_rsa");
    plant(&home, ".cargo/registry/src/id_rsa");
    plant(&home, ".cargo/registry/cache/x/id_ed25519");
    let entry = home.join(".cargo/registry");
    let found = secrets_in(&home, &entry, 50_000, Duration::from_secs(5)).expect("small enough");
    let names: Vec<_> = found.iter().map(|(p, _)| p.strip_prefix(&entry).unwrap().to_path_buf()).collect();
    assert!(names.contains(&PathBuf::from("src/id_rsa")), "a secret name at the top of the source tree: {names:?}");
    assert!(names.contains(&PathBuf::from("cache/x/id_ed25519")), "an ordinary folder is walked: {names:?}");
    assert!(!names.iter().any(|n| n.starts_with("src/index-1/crate-1.0")), "below the top is not walked: {names:?}");
    // Time: an entry that takes longer than its budget is skipped whole, as one over the count is.
    assert!(secrets_in(&home, &entry, 50_000, Duration::ZERO).is_none());
    assert!(secrets_in(&home, &entry, 2, Duration::from_secs(5)).is_none());
    let (words, seen) = toolchain_words_with(&home, 2, Duration::from_secs(5));
    assert!(words.is_empty() && seen.is_empty(), "skipped, never half checked: {words:?}");
    // A source tree larger than the cap still passes, because it is not walked.
    for i in 0..30 {
        plant(&home, &format!(".cargo/registry/src/index-1/c{i}/a/b.rs"));
    }
    let big = toolchain_words_with(&home, 40, Duration::from_secs(5));
    assert!(has(&big.0, "--ro-bind-try", &entry), "{:?}", big.0);
    let _ = std::fs::remove_dir_all(top);
}

/// 8. `Pictures` and `Videos` are bound child by child; nothing is created in the person's folders.
#[test]
fn pictures_and_videos_are_bound_child_by_child_and_nothing_is_made_in_them() {
    let (top, home) = home();
    plant(&home, "Pictures/Holiday/a.png");
    plant(&home, "Pictures/b.png");
    plant(&home, "Videos/c.mkv");
    plant(&home, "Pictures/Screenshots/shot.png");
    symlink(home.join("Documents"), home.join("Pictures/Shortcut")).unwrap();
    let list = |d: &Path| {
        let mut v: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name()).collect();
        v.sort();
        v
    };
    let before = (list(&home.join("Pictures")), list(&home.join("Videos")));
    let words = view_args(&home, &home, &[]).unwrap().0;
    assert_eq!(before, (list(&home.join("Pictures")), list(&home.join("Videos"))), "no folder appears in the real Pictures or Videos");
    assert!(!words.iter().any(|w| Path::new(w) == home.join("Pictures") && words.iter().any(|x| x == "--bind-try")) || !has(&words, "--bind-try", &home.join("Pictures")), "the folder is not bound whole");
    assert!(!has(&words, "--bind-try", &home.join("Pictures")) && !has(&words, "--bind-try", &home.join("Videos")));
    assert!(words.windows(2).any(|w| w[0] == "--remount-ro" && Path::new(&w[1]) == home.join("Pictures")), "Pictures is read-only at the top: {words:?}");
    assert!(words.windows(2).any(|w| w[0] == "--remount-ro" && Path::new(&w[1]) == home.join("Videos")));
    for bound in ["Pictures/Holiday", "Pictures/b.png", "Videos/c.mkv"] {
        assert!(has(&words, "--bind-try", &home.join(bound)), "{bound}: {words:?}");
    }
    for left_out in ["Pictures/Screenshots", "Pictures/Shortcut"] {
        assert!(!words.iter().any(|w| Path::new(w) == home.join(left_out)), "{left_out}");
    }
    // The only tmpfs besides `/tmp` and the home are the two split folders themselves, in the view
    // only: nothing is laid over a place a `reach` could name.
    let masks: Vec<&String> = words.windows(2).filter(|w| w[0] == "--tmpfs").map(|w| &w[1]).collect();
    let mut expected = vec![home.join("Pictures"), home.join("Videos")];
    expected.extend([PathBuf::from("/tmp"), home.clone()]);
    assert!(masks.iter().all(|m| expected.iter().any(|e| Path::new(m) == e)), "no other mask is laid: {words:?}");
    assert!(in_view(&words, &home, &home.join("Pictures/Holiday/a.png")));
    assert!(!in_view(&words, &home, &home.join("Pictures/Screenshots/shot.png")));
    let _ = std::fs::remove_dir_all(top);
}

/// 9. A working directory is the home or inside a shown entry; the rest is refused, `snap` and a
/// link among them.
#[test]
fn a_working_directory_is_inside_a_shown_entry_or_refused() {
    let (top, home) = home();
    plant(&home, "Documents/a/b");
    plant(&home, "snap/app/x");
    plant(&home, "bin/tool");
    plant(&home, "target/t");
    symlink(home.join("target"), home.join("Shortcut")).unwrap();
    for ok in [home.clone(), home.join("Documents"), home.join("Documents/a"), home.join("Documents/a/b")] {
        // A file is no working directory, but the check is on where it is.
        assert!(view_args(&home, &ok, &[]).is_ok(), "{}", ok.display());
    }
    assert!(view_args(&home, &home.join("target/t"), &[]).is_ok(), "a shown folder");
    for bad in [home.join("snap/app"), home.join("bin"), home.join("Shortcut"), home.join("Shortcut/t")] {
        let why = view_args(&home, &bad, &[]).unwrap_err();
        assert!(why.contains("Nothing was run"), "{}: {why}", bad.display());
    }
    let _ = std::fs::remove_dir_all(top);
}

/// 10. SECURITY.md carries the lines the decision lists.
#[test]
fn security_md_says_what_remains() {
    let text = include_str!("../../../../SECURITY.md");
    for line in ["/etc/gitconfig", "`GIT_CONFIG_*`", "`XDG_CONFIG_HOME`", "#1351", "`--ro-bind-fd`", "a plain-named script", "inside a visible folder"] {
        assert!(text.contains(line), "SECURITY.md lacks {line}");
    }
}

/// The list the views are made from is the one list: no second copy of the held type's helpers.
#[test]
fn held_is_empty_when_nothing_is_named() {
    let held = Held::default();
    assert!(held.is_empty() && held.numbers().is_empty());
}
