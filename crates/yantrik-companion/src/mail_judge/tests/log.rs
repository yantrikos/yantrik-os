//! What the judge logs when the store fails: the line, found by its own words, of which kind, and no word of the error (#2174).

use super::*;

fn caught<'a>(lines: &'a [String], words: &str) -> &'a String {
    lines.iter().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no line said `{words}`: {lines:?}"))
}

#[test]
fn an_outcome_that_is_not_written_is_logged_by_kind_and_never_by_the_stores_words() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    // The store refuses the write, and says a marker as it does.
    c.execute_batch(&format!("CREATE TRIGGER refuse BEFORE UPDATE ON agenda_evidence BEGIN SELECT RAISE(ABORT, '{MARK} the store said no'); END;")).unwrap();
    let (_, lines) = yantrik_log_catch::logged(|| {
        for n in 0..3 {
            round(&mem, &c, &p, noon() + n as f64);
        }
    });
    let line = caught(&lines, "mail judge: an outcome was not written");
    assert!(line.contains("kind=\"other\""), "{line}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}

#[test]
fn waiting_mails_that_cannot_be_read_are_logged_by_kind_and_never_by_the_stores_words() {
    let c = db();
    let (mem, _p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    // The table is gone, and a view of the same name stands where it was (the store does not make it again).
    c.execute_batch(&format!("DROP TABLE agenda_evidence; CREATE VIEW agenda_evidence AS SELECT 1 AS \"{MARK}\";")).unwrap();
    let (_, lines) = yantrik_log_catch::logged(|| turn_for(&mem, RUN, RUN, &c, noon(), &[]));
    let line = caught(&lines, "mail judge: the waiting mails could not be read");
    assert!(line.contains("kind="), "{line}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}
