//! What the door logs when the service or the store fails: the line, found by its own words, of which kind, and no word of the error (#2174).

use super::*;

fn caught<'a>(lines: &'a [String], words: &str) -> &'a String {
    lines.iter().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no line said `{words}`: {lines:?}"))
}

fn says_only_its_kind(lines: &[String], words: &str) {
    let line = caught(lines, words);
    assert!(line.contains("kind="), "`{words}` says of which kind: {line}");
    assert!(!line.contains("error="), "`{words}` has no field of the error's: {line}");
    assert!(!line.contains(MARK), "`{words}` holds a word of the error: {line}");
}

#[test]
fn a_service_that_fails_is_logged_by_kind_in_one_line_each_and_never_by_its_words() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1)]);
    svc.set(|s| s.fail.push("email.adapter_describe"));
    svc.install();
    let (_, lines) = yantrik_log_catch::logged(|| {
        assert_eq!(sync_once(), SyncOutcome::Failed);
        assert!(is_enabled().is_err());
        svc.set(|s| {
            s.fail.clear();
            s.fail.push("email.adapter_set_enabled");
        });
        assert!(set_enabled(true).is_err());
    });
    says_only_its_kind(&lines, "mail sense: the mail service could not be asked");
    says_only_its_kind(&lines, "mail sense: describe failed");
    says_only_its_kind(&lines, "mail sense: the switch was not set");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
    assert_eq!(lines.iter().filter(|l| l.contains("could not be asked")).count(), 1, "one line, not a debug and a warn: {lines:?}");
    seam::remove();
}

#[test]
fn a_store_that_is_held_is_logged_as_busy_and_never_by_its_words() {
    let _t = turn();
    let (path, _c) = file_db("log-busy", true);
    let (_release, writer) = hold_writer(&path, Some(Duration::from_millis(600)));
    let held = Connection::open(&path).unwrap();
    held.busy_timeout(Duration::from_millis(50)).unwrap();
    let (r, lines) = yantrik_log_catch::logged(|| remove_unseen(&held));
    writer.join().unwrap();
    assert!(r.is_err());
    says_only_its_kind(&lines, "mail sense: the unseen notes were not removed");
    assert!(caught(&lines, "the unseen notes").contains("kind=\"busy\""), "{lines:?}");
}
