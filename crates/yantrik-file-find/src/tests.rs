use super::*;
use std::cell::{Cell, RefCell};

/// A hand a test puts in the walk.
type Hand = RefCell<Option<Box<dyn Fn(&Path)>>>;

thread_local! {
    /// How many times the full rule was asked of a file (`Judge::may_give`) on this thread.
    pub(super) static FULL_CHECKS: Cell<usize> = const { Cell::new(0) };
    /// A test's hand in the walk: called with each folder about to be opened, after it was found.
    pub(super) static BEFORE_OPEN: Hand = const { RefCell::new(None) };
    /// A test's hand in the walk: called with the folder just opened, before it is read.
    pub(super) static AFTER_OPEN: Hand = const { RefCell::new(None) };
}

fn full_checks() -> usize {
    FULL_CHECKS.with(|n| n.get())
}

fn after_open(hook: impl Fn(&Path) + 'static) {
    AFTER_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
}

fn before_open(hook: impl Fn(&Path) + 'static) {
    BEFORE_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(hook)));
}

fn forget_hook() {
    BEFORE_OPEN.with(|h| *h.borrow_mut() = None);
    AFTER_OPEN.with(|h| *h.borrow_mut() = None);
}

fn touch(path: &Path, age_secs: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
    let when = SystemTime::now() - Duration::from_secs(age_secs);
    std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
}

fn words(text: &str) -> Vec<String> {
    words_of(&json!({ "words": text })).unwrap()
}

fn names(answer: &Value) -> Vec<String> {
    answer["found"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string()).collect()
}

fn all(home: &Path, text: &str, mind: bool) -> Value {
    find(home, &words(text), mind, home, &LIMITS)
}

/// The Mind's rule for the root of a find, as the shell asks it (`open_verdict`): the full rule.
fn root_rule(for_mind: bool, home: &Path) -> impl FnOnce(&str) -> Result<(), String> + '_ {
    move |root| {
        if for_mind && !home_paths::is_listable_folder(&home_paths::stat(root, home)) {
            return Err(format!("a mind's Files stays in the person's home; {root} is not one it may open"));
        }
        Ok(())
    }
}

#[test]
fn words_hold_in_any_order_ignoring_case_spaces_dashes_underscores_and_the_extension() {
    let w = words("trip lighthouse");
    for name in ["Lighthouse Trip.txt", "lighthouse-trip-2024.pdf", "the_trip_to_the_LIGHTHOUSE.odt", "lighthousetrip"] {
        assert!(matches(name, &w), "{name}");
    }
    for name in ["lighthouse.txt", "trip.txt", "photo.lighthouse"] {
        assert!(!matches(name, &w), "{name}");
    }
    assert!(!matches("notes.txt", &words("txt")), "the extension is not searched");
    assert!(words_of(&json!({})).is_err() && words_of(&json!({ "words": " - _ " })).is_err());
    assert!(words_of(&json!({ "words": "a b c d e f g h i" })).is_err());
    assert_eq!(words_of(&json!({ "words": ["Light House", "trip"] })).unwrap(), ["lighthouse", "trip"]);
}

#[test]
fn newest_first_at_most_twenty_and_more_says_so() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..25u64 {
        touch(&dir.path().join(format!("d{}/lighthouse {i}.txt", i % 3)), 1000 + i * 10);
    }
    let answer = all(dir.path(), "lighthouse", true);
    let got = names(&answer);
    assert_eq!(got.len(), 20);
    assert_eq!(answer["more"], true);
    assert_eq!(got[0], "lighthouse 0.txt", "newest first");
    assert_eq!(got[19], "lighthouse 19.txt");
    assert!(answer["found"][0]["path"].as_str().unwrap().starts_with(&dir.path().display().to_string()), "the whole path");
    assert!(answer["found"][0]["modified"].as_str().unwrap().len() == 16, "{}", answer["found"][0]);
    assert_eq!(answer["complete"], true);
    let few = all(dir.path(), "lighthouse 24", true);
    assert_eq!((names(&few), few["more"].clone()), (vec!["lighthouse 24.txt".to_string()], json!(false)));
}

#[test]
fn hidden_names_and_links_are_not_entered_or_listed() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    touch(&dir.path().join("pics/lighthouse a.txt"), 10);
    touch(&dir.path().join(".cache/lighthouse b.txt"), 10);
    touch(&dir.path().join(".lighthouse c.txt"), 10);
    touch(&outside.path().join("lighthouse d.txt"), 10);
    touch(&outside.path().join("sub/lighthouse e.txt"), 10);
    std::os::unix::fs::symlink(outside.path(), dir.path().join("pics/out")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("lighthouse d.txt"), dir.path().join("lighthouse link.txt")).unwrap();
    for mind in [true, false] {
        assert_eq!(names(&all(dir.path(), "lighthouse", mind)), ["lighthouse a.txt"], "mind: {mind}");
    }
}

/// A folder a Mind may not list is not entered and leaves no trace: no name, no count.
#[test]
fn a_folder_the_caller_may_not_list_never_shows_up_not_even_as_a_count() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    touch(&home.join("docs/lighthouse ok.txt"), 10);
    touch(&home.join("Pictures/Screenshots/lighthouse shot.png"), 10);
    touch(&home.join("Videos/Recordings/lighthouse rec.mp4"), 10);
    let mind_saw = all(home, "lighthouse", true);
    assert_eq!(names(&mind_saw), ["lighthouse ok.txt"]);
    assert_eq!(mind_saw["complete"], true, "{mind_saw}");
    let said = mind_saw.to_string();
    assert!(!said.contains("Screenshots") && !said.contains("Recordings") && !said.contains("shot") && !said.contains("hidden"), "{said}");
    // A folder that is protected as a whole, found by a walk that starts above it.
    let root = home.join("docs");
    assert_eq!(names(&find(&root, &words("lighthouse"), true, home, &LIMITS)), ["lighthouse ok.txt"]);
    // Outside the home, a Mind is not let in at the root of the walk.
    let elsewhere = tempfile::tempdir().unwrap();
    touch(&elsewhere.path().join("lighthouse x.txt"), 10);
    assert!(names(&find(elsewhere.path(), &words("lighthouse"), true, home, &LIMITS)).is_empty());
    assert_eq!(names(&find(elsewhere.path(), &words("lighthouse"), false, home, &LIMITS)), ["lighthouse x.txt"]);
}

#[test]
fn the_bounds_hold_and_the_answer_says_which_stopped_it() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..30 {
        touch(&dir.path().join(format!("f{i}.txt")), 10);
    }
    touch(&dir.path().join("a/b/c/lighthouse deep.txt"), 10);
    let tight = Limits { results: 20, looked_at: 10, budget: Duration::from_secs(3), depth: 8 };
    let by_entries = find(dir.path(), &words("lighthouse"), true, dir.path(), &tight);
    assert_eq!(by_entries["looked_at"], 10);
    assert_eq!(by_entries["complete"], false);
    assert!(by_entries["stopped_early"].as_str().unwrap().starts_with("entries"), "{by_entries}");
    let none = Limits { results: 20, looked_at: 20_000, budget: Duration::ZERO, depth: 8 };
    let by_time = find(dir.path(), &words("lighthouse"), true, dir.path(), &none);
    assert!(by_time["stopped_early"].as_str().unwrap().starts_with("time"), "{by_time}");
    assert_eq!(by_time["complete"], false);
    let shallow = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 1 };
    let by_depth = find(dir.path(), &words("lighthouse"), true, dir.path(), &shallow);
    assert!(names(&by_depth).is_empty() && by_depth["complete"] == false && by_depth["not_entered"].is_string(), "{by_depth}");
    assert!(by_depth.get("stopped_early").is_none());
    assert_eq!(all(dir.path(), "lighthouse", true)["complete"], true);
}

fn mind_home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    touch(&home.join("docs/lighthouse ok.txt"), 10);
    touch(&home.join("docs/other.txt"), 10);
    dir
}

/// What a Mind is told is made only of what it may see: a dotfile, a link, a protected file and
/// a protected folder add nothing to `looked_at`, and their absence is the same answer.
#[test]
fn a_mind_counts_only_what_it_may_see_so_nothing_can_be_subtracted() {
    let plain = mind_home();
    let busy = mind_home();
    let (h, outside) = (busy.path(), tempfile::tempdir().unwrap());
    touch(&h.join(".hidden"), 10);
    touch(&h.join(".lighthouse secret.txt"), 10);
    touch(&h.join("docs/.dot"), 10);
    touch(&h.join(".ssh/id_rsa"), 10);
    touch(&h.join("Pictures/Screenshots/lighthouse shot.png"), 10);
    touch(&h.join("Videos/Recordings/rec.mp4"), 10);
    touch(&outside.path().join("lighthouse out.txt"), 10);
    std::os::unix::fs::symlink(outside.path(), h.join("link to a folder")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("lighthouse out.txt"), h.join("link to a file.txt")).unwrap();
    let (a, b) = (all(plain.path(), "lighthouse", true), all(h, "lighthouse", true));
    // Pictures and Videos are real folders a Mind may list (only their protected places are not),
    // so they are the two entries that differ; everything else is not counted.
    let extra = b["looked_at"].as_u64().unwrap() - a["looked_at"].as_u64().unwrap();
    assert_eq!(extra, 2, "{a} {b}");
    assert_eq!(names(&a), names(&b));
    assert_eq!(b["complete"], true, "{b}");
    let said = b.to_string();
    for leak in ["Screenshots", "Recordings", ".ssh", ".hidden", ".dot", "secret", "link to", "out.txt", "id_rsa"] {
        assert!(!said.contains(leak), "{leak}: {said}");
    }
    // What the person is shown is not limited this way, and the dotfiles are still not listed.
    let theirs = names(&all(h, "lighthouse", false));
    assert!(theirs.contains(&"lighthouse shot.png".to_string()) && !theirs.iter().any(|n| n.contains("secret")), "{theirs:?}");
}

/// The exact count: a directory of only things a Mind may not see counts as nothing at all.
#[test]
fn a_folder_of_unseen_names_is_counted_as_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    for i in 0..10 {
        touch(&h.join(format!(".hidden{i}")), 10);
    }
    std::fs::create_dir_all(h.join("Pictures/Screenshots")).unwrap();
    let tight = Limits { results: 20, looked_at: 5, budget: Duration::from_secs(3), depth: 8 };
    let answer = find(h, &words("lighthouse"), true, h, &tight);
    // `docs` and `Pictures`; then `lighthouse a.txt`: three entries, below the bound of five.
    assert_eq!(answer["looked_at"], 3, "{answer}");
    assert_eq!(answer["complete"], true, "{answer}");
    assert!(answer.get("stopped_early").is_none(), "{answer}");
    assert_eq!(names(&answer), ["lighthouse a.txt"]);
    // Past four times the bound of work the walk still stops, and says the bound, not a count.
    for i in 10..60 {
        touch(&h.join(format!(".hidden{i}")), 10);
    }
    let busy = find(h, &words("lighthouse"), true, h, &tight);
    assert!(busy["stopped_early"].as_str().unwrap().starts_with("entries: stopped after looking at 5 entries"), "{busy}");
    assert!(busy["looked_at"].as_u64().unwrap() <= 3, "{busy}");
}

/// At the depth limit, a folder the Mind may not list sets neither `not_entered` nor
/// `complete`; one it may list does.
#[test]
fn at_the_depth_limit_a_folder_a_mind_may_not_list_leaves_no_trace() {
    let shallow = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 0 };
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("lighthouse top.txt"), 10);
    std::fs::create_dir_all(h.join("Pictures/Screenshots")).unwrap();
    std::fs::create_dir_all(h.join(".ssh")).unwrap();
    // Depth 0 reads `h` alone: `Pictures` is a folder a Mind may list (deeper), Screenshots is below it.
    let a = find(h, &words("lighthouse"), true, h, &shallow);
    assert_eq!((a["complete"].clone(), a["not_entered"].is_string()), (json!(false), true), "{a}");
    let only_protected = tempfile::tempdir().unwrap();
    let p = only_protected.path();
    touch(&p.join("lighthouse top.txt"), 10);
    std::fs::create_dir_all(p.join(".ssh")).unwrap();
    std::fs::create_dir_all(p.join(".config/labwc")).unwrap();
    let b = find(p, &words("lighthouse"), true, p, &shallow);
    assert_eq!(b["complete"], true, "{b}");
    assert!(b.get("not_entered").is_none(), "{b}");
    // The protected place by name, as a folder at the limit.
    let protected = tempfile::tempdir().unwrap();
    let q = protected.path();
    touch(&q.join("lighthouse top.txt"), 10);
    std::fs::create_dir_all(q.join("Pictures/Screenshots")).unwrap();
    let c = find(&q.join("Pictures"), &words("lighthouse"), true, q, &Limits { depth: 0, ..LIMITS });
    assert_eq!(c["complete"], true, "{c}");
    assert!(c.get("not_entered").is_none(), "{c}");
    // The person is told of every folder not entered.
    let d = find(h, &words("lighthouse"), false, h, &shallow);
    assert!(d["not_entered"].is_string(), "{d}");
}

/// A folder a Mind may list but that cannot be read is a gap in the answer, said without a name.
#[test]
fn an_unreadable_or_oddly_named_folder_makes_the_answer_incomplete_without_naming_it() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    let sealed = h.join("sealed");
    std::fs::create_dir_all(&sealed).unwrap();
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = std::fs::read_dir(&sealed).is_ok(); // running as root
    let a = find(h, &words("lighthouse"), true, h, &LIMITS);
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !readable_anyway {
        assert_eq!(a["complete"], false, "{a}");
        assert!(!a.to_string().contains("sealed"), "{a}");
    }
    // A folder whose name is not text cannot be judged by the rule, so it is not entered.
    let odd = h.join(std::ffi::OsStr::from_bytes(b"odd\xff"));
    std::fs::create_dir_all(&odd).unwrap();
    std::fs::write(odd.join("lighthouse x.txt"), "x").unwrap();
    let b = find(h, &words("lighthouse"), true, h, &LIMITS);
    assert_eq!(b["complete"], false, "{b}");
    assert_eq!(names(&b), ["lighthouse a.txt"], "{b}");
    assert!(b["not_read"].is_string() && !b.to_string().contains("odd"), "{b}");
    // A folder that was there when listed and has gone by the time it is opened is a gap, too.
    for mind in [true, false] {
        let gone = find(&h.join("vanished"), &words("lighthouse"), mind, h, &LIMITS);
        assert_eq!((gone["complete"].clone(), gone["not_read"].is_string()), (json!(false), true), "mind: {mind} {gone}");
        assert!(matches!(open_listable(&h.join("vanished"), false, &Judge::new(h, mind, h)), Opened::Unjudged), "mind: {mind}");
    }
    // The person lists wherever they can, an odd name too.
    assert_eq!(find(h, &words("lighthouse"), false, h, &LIMITS)["found"].as_array().unwrap().len(), 2);
}

/// A folder is opened without following a link, and the handle that is read is the one judged.
#[test]
fn a_folder_is_opened_without_following_a_link_and_the_handle_is_judged() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    let outside = tempfile::tempdir().unwrap();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&outside.path().join("lighthouse b.txt"), 10);
    std::os::unix::fs::symlink(outside.path(), h.join("out")).unwrap();
    for mind in [true, false] {
        let judge = Judge::new(h, mind, h);
        assert!(matches!(open_listable(&h.join("out"), false, &judge), Opened::Refused), "a link is never entered (mind: {mind})");
        assert!(matches!(open_listable(&h.join("docs"), false, &judge), Opened::Handle(_)));
        assert!(matches!(open_listable(&h.join("docs/lighthouse a.txt"), false, &judge), Opened::Refused), "not a folder");
    }
    // The root the caller named may be a link; for a Mind it is judged as the folder it is.
    assert!(matches!(open_listable(&h.join("out"), true, &Judge::new(h, false, h)), Opened::Handle(_)));
    assert!(matches!(open_listable(&h.join("out"), true, &Judge::new(h, true, h)), Opened::Refused), "a link out of the home, by its handle");
    // The same folder is let in under one home and refused under another.
    let handle = std::fs::File::open(h.join("docs")).unwrap();
    let real = real_of(&handle).unwrap();
    assert_eq!(real, std::fs::canonicalize(h.join("docs")).unwrap());
    assert!(may_list(&real, h));
    assert!(!may_list(&real, outside.path()));
    // A link named as a protected place is refused by its name even if it leads somewhere allowed.
    std::fs::create_dir_all(h.join("Pictures")).unwrap();
    std::os::unix::fs::symlink(h.join("docs"), h.join("Pictures/Screenshots")).unwrap();
    assert!(!may_list(&h.join("Pictures/Screenshots"), h));
    let judge = Judge::new(h, true, h);
    assert!(matches!(open_listable(&h.join("Pictures/Screenshots"), true, &judge), Opened::Refused), "by its spelling, though its handle is allowed");
    assert!(names(&find(&h.join("Pictures/Screenshots"), &words("lighthouse"), true, h, &LIMITS)).is_empty());
    assert_eq!(names(&find(&h.join("Pictures/Screenshots"), &words("lighthouse"), false, h, &LIMITS)), ["lighthouse a.txt"]);
}

/// A protected name is judged before it is matched: the walk does the same thing for a protected
/// file that matches and one that does not, and neither is counted or given.
#[test]
fn protection_is_judged_before_the_name_is_matched() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("lighthouse ok.txt"), 10);
    std::fs::write(h.join("id_rsa"), "k").unwrap();
    let plain = tempfile::tempdir().unwrap();
    touch(&plain.path().join("lighthouse ok.txt"), 10);
    // The file is there and matches, and the Mind's answer is the answer for a home without it.
    let before = full_checks();
    let (asked, without) = (find(h, &words("id_rsa"), true, h, &LIMITS), find(plain.path(), &words("id_rsa"), true, plain.path(), &LIMITS));
    assert!(names(&asked).is_empty(), "{asked}");
    assert_eq!(asked, without, "a protected file is neither counted nor flagged: {asked} {without}");
    assert_eq!(full_checks(), before, "the full rule is not asked of a protected name");
    assert!(!asked.to_string().contains("id_rsa\""), "{asked}");
    // The person's own find shows it: it is theirs.
    assert_eq!(names(&find(h, &words("id_rsa"), false, h, &LIMITS)), ["id_rsa"]);
}

/// The quick judgement (the protected places, worked out once) and the full rule agree on the names
/// people keep secrets under: what the full rule calls protected is not given, not counted and no
/// gap; what it does not is given.
#[test]
fn the_places_worked_out_once_and_the_full_rule_agree_on_protected_names() {
    let names_tried = [
        "id_rsa", "id_ed25519", "credentials.json", "token.json", "secrets.yaml", "api_key.txt", "private.pem", "server.key",
        "my.kdbx", "known_hosts", "wallet.dat", "service-account.json", "notes.txt", "secret santa.txt", "id_rsa.pub", "id_rsa.bak",
        "cert.p12", "tokens.json", "passwords.txt", ".netrc", "kubeconfig", "config.json",
    ];
    let mut protected_by_the_rule = 0;
    for name in names_tried {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("docs/lighthouse ok.txt"), 10);
        let bare = all(h, "lighthouse", true);
        std::fs::write(h.join("docs").join(name), "k").unwrap();
        let full = home_paths::stat(&h.join("docs").join(name).to_string_lossy(), h);
        let word = name.trim_start_matches('.').split('.').next().unwrap();
        let said = find(h, &words(word), true, h, &LIMITS);
        if full["reason"] == json!("protected") {
            protected_by_the_rule += 1;
            assert!(names(&said).iter().all(|n| n != name), "{name} is protected: {said}");
            assert_eq!(said["complete"], true, "{name} must not be a gap: {said}");
            assert_eq!(said["looked_at"], bare["looked_at"], "{name} must not be counted: {said} {bare}");
        } else {
            assert_eq!(full["exists"], json!(true), "{name}: {full}");
            assert!(names(&said).iter().any(|n| n == name), "{name} is not protected, so it is given: {said}");
        }
    }
    assert!(protected_by_the_rule >= 8, "the table must hold names the rule really protects ({protected_by_the_rule})");
}

/// The ordinary home (#1907, round 3): 3,000 photos in 300 folders and one file that matches.
/// A Mind finds it well inside the limits, and says it looked at everything.
#[test]
fn a_mind_finds_one_file_among_three_thousand_ordinary_ones_inside_the_limits() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    for folder in 0..300 {
        std::fs::create_dir_all(h.join(format!("Photos/trip {folder}"))).unwrap();
        for photo in 0..10 {
            std::fs::write(h.join(format!("Photos/trip {folder}/IMG_{folder:03}{photo}.jpg")), "x").unwrap();
        }
    }
    touch(&h.join("Papers/2025/lighthouse trip.txt"), 10);
    let checks = full_checks();
    let started = Instant::now();
    let mind = find(h, &words("lighthouse trip"), true, h, &LIMITS);
    let took = started.elapsed();
    assert_eq!(names(&mind), ["lighthouse trip.txt"], "{mind}");
    assert_eq!(mind["complete"], true, "{mind}");
    assert!(mind.get("stopped_early").is_none(), "{mind}");
    assert!(mind["looked_at"].as_u64().unwrap() > 3_000, "{mind}");
    // The full rule ran once: for the one name that matched. Not for the 3,000 that did not.
    assert_eq!(full_checks() - checks, 1);
    let started = Instant::now();
    let person = find(h, &words("lighthouse trip"), false, h, &LIMITS);
    let theirs = started.elapsed();
    assert_eq!(names(&person), ["lighthouse trip.txt"]);
    eprintln!("3,000 files in 300 folders: a Mind {took:?}, the person {theirs:?}");
    // The limit is 3 s; the person's own find takes milliseconds. A Mind is held to well under
    // half the limit, which leaves a slow disk room.
    assert!(took < Duration::from_millis(1_200), "a Mind took {took:?} (the person {theirs:?})");
}

/// Folders are as cheap: 3,000 of them are all entered.
#[test]
fn a_mind_enters_three_thousand_folders_inside_the_limits() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    for folder in 0..3_000 {
        std::fs::create_dir_all(h.join(format!("Albums/a{}/b{folder}", folder % 50))).unwrap();
    }
    touch(&h.join("Albums/a7/b7/lighthouse trip.txt"), 10);
    let started = Instant::now();
    let mind = find(h, &words("lighthouse trip"), true, h, &LIMITS);
    let took = started.elapsed();
    eprintln!("3,000 folders: a Mind {took:?}");
    assert_eq!(names(&mind), ["lighthouse trip.txt"], "{mind}");
    assert_eq!(mind["complete"], true, "{mind}");
    assert!(took < Duration::from_millis(1_800), "a Mind took {took:?}");
}

/// What a name costs does not say whether it is protected: the full rule is asked of a name only
/// when it matches, and a protected name is never asked.
#[test]
fn the_full_rule_is_asked_only_of_names_that_match_and_never_of_protected_ones() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    for i in 0..200 {
        touch(&h.join(format!("docs/photo {i}.jpg")), 10);
    }
    std::fs::write(h.join("docs/id_rsa"), "k").unwrap();
    std::fs::write(h.join("docs/credentials.json"), "k").unwrap();
    let start = full_checks();
    let none = find(h, &words("zzz"), true, h, &LIMITS);
    assert_eq!((full_checks() - start, none["found"].as_array().unwrap().len()), (0, 0), "nothing matched, nothing asked");
    let protected = find(h, &words("id_rsa credentials"), true, h, &LIMITS);
    assert_eq!(full_checks() - start, 0, "a protected name that matches is not asked either: {protected}");
    let some = find(h, &words("photo 1"), true, h, &LIMITS);
    let matching = (0..200).filter(|i| matches(&format!("photo {i}.jpg"), &words("photo 1"))).count();
    assert!(matching > 20 && some["more"] == json!(true), "{some}");
    assert_eq!(full_checks() - start, matching, "once for each name that matched, and no other");
}

/// A file with a second name cannot be judged by where its name is, so a Mind is not given it,
/// and the answer says it is not everything (without which file).
#[test]
fn a_hard_linked_file_is_left_out_and_the_answer_is_not_complete() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&h.join("docs/original.txt"), 10);
    std::fs::hard_link(h.join("docs/original.txt"), h.join("docs/lighthouse linked.txt")).unwrap();
    let mind = find(h, &words("lighthouse"), true, h, &LIMITS);
    assert_eq!(names(&mind), ["lighthouse a.txt"], "{mind}");
    assert_eq!(mind["complete"], false, "{mind}");
    assert!(mind["not_read"].is_string() && !mind.to_string().contains("linked"), "{mind}");
    // The person is shown it: it is theirs.
    assert_eq!(names(&find(h, &words("lighthouse"), false, h, &LIMITS)).len(), 2);
}

/// A name that begins or ends in a space is judged by the rule as a different name (it trims
/// them), so neither it nor what is in it is given to a Mind, and the answer is not complete.
#[test]
fn a_name_with_a_space_at_its_edge_is_not_complete_for_a_mind() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&h.join("spaced /lighthouse in a folder.txt"), 10);
    touch(&h.join("docs/lighthouse spaced.txt "), 10);
    touch(&h.join("docs/ lighthouse lead.txt"), 10);
    let mind = find(h, &words("lighthouse"), true, h, &LIMITS);
    assert_eq!(names(&mind), ["lighthouse a.txt"], "{mind}");
    assert_eq!(mind["complete"], false, "{mind}");
    assert!(mind["not_read"].is_string() && !mind.to_string().contains("spaced"), "{mind}");
    assert_eq!(names(&find(h, &words("lighthouse"), false, h, &LIMITS)).len(), 4);
}

/// The folder the walk starts on was judged when the plan was made; if it is swapped for a link
/// to somewhere a Mind may not go before the walk opens it, nothing is read and the answer is
/// not complete.
#[test]
fn a_starting_folder_swapped_after_the_first_check_gives_nothing_and_is_not_complete() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&h.join(".ssh/lighthouse key.txt"), 10);
    let args = json!({ "words": "lighthouse", "path": "~/docs" });
    let planned = plan(&args, h, root_rule(true, h)).expect("the folder passes when it is first checked");
    std::fs::rename(h.join("docs"), h.join("docs-moved")).unwrap();
    std::os::unix::fs::symlink(h.join(".ssh"), h.join("docs")).unwrap();
    let answered = answer(&planned, true, h, &LIMITS);
    assert!(names(&answered).is_empty(), "{answered}");
    assert_eq!(answered["complete"], false, "{answered}");
    assert!(!answered.to_string().contains("key") && !answered.to_string().contains(".ssh"), "{answered}");
}

/// The walk's own root passes the full rule as spelled, and then again as its handle really is: a
/// root swapped for a link into a protected place between the two is refused by its handle.
#[test]
fn a_root_swapped_between_its_two_checks_is_refused_by_its_handle() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&h.join(".ssh/lighthouse key.txt"), 10);
    let h2 = h.to_path_buf();
    before_open(move |about_to_open| {
        if about_to_open == h2.join("docs") {
            std::fs::rename(h2.join("docs"), h2.join("docs-moved")).unwrap();
            std::os::unix::fs::symlink(h2.join(".ssh"), h2.join("docs")).unwrap();
        }
    });
    let mind = find(&h.join("docs"), &words("lighthouse"), true, h, &LIMITS);
    forget_hook();
    assert!(names(&mind).is_empty() && !mind.to_string().contains("key"), "{mind}");
    assert_eq!(mind["complete"], false, "{mind}");
    // The person's own find follows the root they named, wherever it leads.
    let h2 = h.to_path_buf();
    assert!(names(&find(&h2.join("docs"), &words("lighthouse"), false, h, &LIMITS)).iter().any(|n| n.contains("key")));
}

/// A folder reached through a link in the middle of its path is judged as the place it really is.
#[test]
fn a_folder_reached_through_a_linked_parent_is_judged_where_it_really_is() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse a.txt"), 10);
    touch(&h.join(".ssh/sub/lighthouse key.txt"), 10);
    std::os::unix::fs::symlink(h.join(".ssh"), h.join("docs/inside")).unwrap();
    // `docs/inside` is a link, never entered; `docs/inside/sub` is a real folder whose parent is
    // a link into a protected place: opened as such, it is refused by what its handle is.
    assert!(matches!(open_listable(&h.join("docs/inside/sub"), false, &Judge::new(h, true, h)), Opened::Refused));
    assert!(matches!(open_listable(&h.join("docs/inside/sub"), false, &Judge::new(h, false, h)), Opened::Handle(_)));
    let mind = find(h, &words("lighthouse"), true, h, &LIMITS);
    assert_eq!(names(&mind), ["lighthouse a.txt"], "{mind}");
    assert!(!mind.to_string().contains("key"), "{mind}");
}

/// The swap that the handle's own verdict is for: a folder the walk found as an ordinary one has a
/// link put in the middle of its path before it is opened, so that it opens inside a protected place.
/// Nothing is read from it, and the answer is not complete.
#[test]
fn a_folder_swapped_for_a_path_into_a_protected_place_is_refused_by_its_handle() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("a/b/c/lighthouse fine.txt"), 10);
    touch(&h.join(".ssh/c/lighthouse key.txt"), 10);
    let (moved, h2) = (h.join("a-b-moved"), h.to_path_buf());
    // `a/b/c` was found, as an ordinary folder, when `a/b` was listed. Before it is opened `a/b` is
    // replaced by a link to the protected place: `a/b/c` is then really `.ssh/c`.
    before_open(move |about_to_open| {
        if about_to_open == h2.join("a/b/c") {
            std::fs::rename(h2.join("a/b"), &moved).unwrap();
            std::os::unix::fs::symlink(h2.join(".ssh"), h2.join("a/b")).unwrap();
        }
    });
    let mind = find(h, &words("lighthouse"), true, h, &LIMITS);
    forget_hook();
    assert!(!mind.to_string().contains("key") && !mind.to_string().contains(".ssh"), "{mind}");
    assert_eq!(mind["complete"], false, "a folder was refused after it was found: {mind}");
}

/// The handle is what is read: a folder swapped for a link after it was opened is still read as the
/// folder that was judged, not as whatever the path leads to now.
#[test]
fn what_is_read_is_the_opened_handle_not_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    touch(&h.join("docs/lighthouse fine.txt"), 10);
    touch(&h.join("other/lighthouse swapped.txt"), 10);
    let h2 = h.to_path_buf();
    after_open(move |opened| {
        if opened == h2.join("docs") {
            std::fs::rename(h2.join("docs"), h2.join("docs-moved")).unwrap();
            std::os::unix::fs::symlink(h2.join("other"), h2.join("docs")).unwrap();
        }
    });
    let mind = find(&h.join("docs"), &words("lighthouse"), true, h, &LIMITS);
    forget_hook();
    // Read by the path, the walk would list `other` and give its file (an allowed place, so the
    // full rule would pass it). Read by the handle it lists `lighthouse fine.txt`, which is not
    // there under that path any more: not given, and the answer says so.
    assert!(!mind.to_string().contains("swapped"), "a path was read: {mind}");
    assert_eq!(mind["complete"], false, "{mind}");
}

/// The last step of a folder's path is never followed: one swapped for a link after it was found
/// is not entered, and the answer says it is not everything.
#[test]
fn a_folder_swapped_for_a_link_after_it_was_found_is_not_entered() {
    for mind in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("docs/mid/sub/lighthouse fine.txt"), 10);
        touch(&h.join("other/lighthouse elsewhere.txt"), 10);
        let h2 = h.to_path_buf();
        // Found when `mid` was listed; replaced by a link to another folder before it is opened.
        before_open(move |about_to_open| {
            if about_to_open == h2.join("docs/mid/sub") {
                std::fs::rename(h2.join("docs/mid/sub"), h2.join("docs/mid/sub-moved")).unwrap();
                std::os::unix::fs::symlink(h2.join("other"), h2.join("docs/mid/sub")).unwrap();
            }
        });
        let said = find(&h.join("docs"), &words("lighthouse"), mind, h, &LIMITS);
        forget_hook();
        assert!(!said.to_string().contains("elsewhere"), "mind {mind}: a link was followed: {said}");
        assert_eq!(said["complete"], false, "mind {mind}: {said}");
    }
}

/// `files_find` as a Mind, whole: the root is judged by the rule `files_list` uses, and the answer
/// carries nothing the rule hides.
#[test]
fn find_as_a_mind_judges_the_root_and_hides_what_the_rule_hides() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    let outside = tempfile::tempdir().unwrap();
    touch(&h.join("docs/lighthouse ok.txt"), 10);
    touch(&h.join("Pictures/Screenshots/lighthouse shot.png"), 10);
    touch(&h.join(".ssh/lighthouse key"), 10);
    touch(&outside.path().join("lighthouse out.txt"), 10);
    std::os::unix::fs::symlink(outside.path(), h.join("out")).unwrap();
    let args = |path: &str| json!({ "words": "lighthouse", "path": path });
    let at = |path: &str, mind: bool| plan(&args(path), h, root_rule(mind, h)).map(|p| answer(&p, mind, h, &LIMITS));
    let home_s = h.display().to_string();
    // Roots a Mind is refused, each by the rule, none by luck.
    for root in [
        outside.path().display().to_string(),
        "/etc".to_string(),
        format!("{home_s}/Pictures/Screenshots"),
        format!("{home_s}/.ssh"),
        format!("{home_s}/out"),
        format!("{home_s}/nothing-here"),
        format!("{home_s}/docs/lighthouse ok.txt"),
        "~/../x".to_string(),
        "relative/dir".to_string(),
    ] {
        assert!(at(&root, true).is_err(), "a Mind is refused {root}");
    }
    // The person goes where they can, but not through `..` or a relative path.
    assert!(at(&outside.path().display().to_string(), false).is_ok());
    assert!(at("~/../x", false).is_err() && at("relative/dir", false).is_err());
    // The default root is the home, and the answer says where, what for, and nothing else.
    let ok = plan(&json!({ "words": "lighthouse trip, ok" }), h, root_rule(true, h)).map(|p| answer(&p, true, h, &LIMITS)).unwrap();
    assert_eq!(ok["in"], json!(home_s));
    assert_eq!(ok["words"], json!(["lighthouse", "trip", "ok"]));
    let from_docs = at("~/docs", true).unwrap();
    assert_eq!(names(&from_docs), ["lighthouse ok.txt"]);
    assert_eq!(from_docs["in"], json!(format!("{home_s}/docs")));
    // Over the home: only what it may see, and no sign of the rest.
    let all_of_it = at("~", true).unwrap();
    assert_eq!(names(&all_of_it), ["lighthouse ok.txt"]);
    for leak in ["Screenshots", ".ssh", "shot", "out.txt", "/out"] {
        assert!(!all_of_it.to_string().contains(leak), "{leak}: {all_of_it}");
    }
    // The person's own find lists the screenshot too (it is theirs), and still not hidden names.
    let theirs = at("~", false).unwrap();
    assert_eq!(names(&theirs).len(), 2, "{theirs}");
}

/// Nothing in the walk reaches a screen: it is a crate of its own, with no UI to reach.
#[test]
fn nothing_here_reaches_the_screen() {
    let manifest = include_str!("../Cargo.toml");
    let deps = &manifest[manifest.find("[dependencies]").unwrap()..];
    for dep in ["slint", "yantrik-ui", "yantrik-app"] {
        assert!(!deps.contains(dep), "yantrik-file-find must not depend on `{dep}`");
    }
    let src = include_str!("lib.rs");
    let src = &src[..src.find("#[cfg(test)]").unwrap()];
    for token in ["get_current_screen", "set_current_screen", "ensure_files_screen", "invoke_", "get_file_browser", "ui."] {
        assert!(!src.contains(token), "the walk must not touch the screen: `{token}`");
    }
}
