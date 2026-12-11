//! What a Mind made in one turn, found in the OS's own record (#1670, slice 1).
//!
//! A record belongs to a turn when the agent that made it is the turn's agent and it was written
//! while the turn ran. Nothing else matches: not what the Mind wrote, not another agent's record,
//! not the person's, not a record from before the turn. The functions here take records and a turn's
//! window and nothing else: no message text goes in, so none can make a row.

/// How the record stands. The conversation draws the same three states the desk's row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Done,
    /// It left this machine and cannot be called back.
    Sent,
    TakenBack,
}

/// One record of what was made, as much of it as matching and drawing need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    /// Unix seconds it was written.
    pub unix: u64,
    /// The agent that made it, as the record names it (the verified maker, never a claim).
    pub maker: String,
    pub standing: Standing,
    pub can_take_back: bool,
}

/// The turn a record may belong to: who ran it and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The names the turn's agent answers to. A record names its maker by one of these.
    pub names: Vec<String>,
    pub started: u64,
    /// `None` while the turn is still running.
    pub ended: Option<u64>,
}

/// A record is written a moment after the call that made it returns; the turn may have closed in
/// between. Short, so a record of the next turn of the same agent is not taken for this one.
pub const GRACE_SECS: u64 = 3;

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    !a.is_empty() && a == b
}

/// The records that belong to `turn`, oldest first.
pub fn for_turn<'a>(records: &'a [Record], turn: &Window) -> Vec<&'a Record> {
    let mut mine: Vec<&Record> = records
        .iter()
        .filter(|r| turn.names.iter().any(|n| same(n, &r.maker)))
        .filter(|r| r.unix >= turn.started && turn.ended.is_none_or(|end| r.unix <= end + GRACE_SECS))
        .collect();
    mine.sort_by_key(|r| r.unix);
    mine
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, unix: u64, maker: &str, standing: Standing) -> Record {
        Record { id: id.into(), unix, maker: maker.into(), standing, can_take_back: standing == Standing::Done }
    }
    fn turn(started: u64, ended: Option<u64>) -> Window {
        Window { names: vec!["Hermes".into(), "mind:7".into()], started, ended }
    }
    fn ids(v: Vec<&Record>) -> Vec<&str> {
        v.into_iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn the_right_turn_gets_its_record() {
        let all = [rec("a", 150, "Hermes", Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["a"]);
        assert!(for_turn(&all, &turn(300, Some(400))).is_empty(), "a later turn does not");
    }

    #[test]
    fn a_turn_with_none_has_none() {
        assert!(for_turn(&[], &turn(100, Some(200))).is_empty());
    }

    #[test]
    fn two_things_in_one_turn_come_oldest_first() {
        let all = [rec("late", 180, "Hermes", Standing::Done), rec("early", 120, "hermes ", Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["early", "late"]);
    }

    #[test]
    fn another_agents_record_is_never_shown() {
        let all = [rec("x", 150, "Pi", Standing::Done), rec("y", 150, "", Standing::Done), rec("z", 150, "the shell's own pass", Standing::Done)];
        assert!(for_turn(&all, &turn(100, Some(200))).is_empty());
        let nameless = Window { names: vec![String::new()], started: 100, ended: None };
        assert!(for_turn(&all, &nameless).is_empty(), "an empty name matches no record, not even one with no maker");
    }

    #[test]
    fn a_record_from_before_the_turn_is_not_this_turns() {
        let all = [rec("old", 99, "Hermes", Standing::Done)];
        assert!(for_turn(&all, &turn(100, Some(200))).is_empty());
    }

    #[test]
    fn a_record_just_after_the_turn_closed_still_is_but_a_later_one_is_not() {
        let all = [rec("near", 202, "Hermes", Standing::Done), rec("far", 210, "Hermes", Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["near"]);
    }

    #[test]
    fn a_turn_still_running_takes_what_has_been_written_so_far() {
        let all = [rec("a", 5_000, "Hermes", Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, None))), ["a"]);
    }

    #[test]
    fn a_record_taken_back_stays_in_its_turn_and_says_so() {
        let all = [rec("a", 150, "Hermes", Standing::TakenBack), rec("b", 160, "Hermes", Standing::Sent)];
        let got = for_turn(&all, &turn(100, Some(200)));
        assert_eq!(got.iter().map(|r| r.standing).collect::<Vec<_>>(), [Standing::TakenBack, Standing::Sent]);
        assert!(got.iter().all(|r| !r.can_take_back));
    }

    /// The conversation's rows come from the record type and never from a message's text: the
    /// module that builds them takes records and a window, and mentions no message, content or text.
    #[test]
    fn the_conversation_builds_rows_only_from_the_record() {
        let src = include_str!("../../yantrik-ui/src/wire/lens_deeds.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for banned in ["content", "markdown", "parse_content", "reply_text", "block.text"] {
            assert!(!code.contains(banned), "lens_deeds.rs reads `{banned}`: rows may come from the record alone");
        }
        assert!(code.contains("deeds::for_turn"), "the match is the kit's, one place");
        assert!(code.contains("receipts::since"), "the record is the OS's own");
    }
}
