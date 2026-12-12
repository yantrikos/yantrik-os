//! What a Mind made in one turn, found in the OS's own record (#1670, slice 1).
//!
//! A record belongs to a turn when the agent the OS verified as its maker is the turn's agent (by id) and it was written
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
    /// The agent that made it, as the OS verified it when the record was written (`pi:c-7f3a91`, from
    /// the agent's token and the kernel's ancestry; never a name the caller gave). Empty when the OS
    /// established none: such a record is shown in no turn.
    pub agent: String,
    /// The record is the companion's own: the OS sorted the caller as the built-in companion.
    pub companion: bool,
    pub standing: Standing,
    pub can_take_back: bool,
}

/// The turn a record may belong to: who ran it and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The turn's agent, by id. A record belongs to the turn only when its verified agent is this one.
    pub agent: String,
    /// The turn is the built-in companion's, which has no agent token: its records name it as the companion.
    pub companion: bool,
    pub started: u64,
    /// `None` while the turn is still running.
    pub ended: Option<u64>,
    /// When the same agent's next turn started, if there is one: the grace after `ended` stops there.
    pub next_started: Option<u64>,
}

/// A record is written a moment after the call that made it returns; the turn may have closed in
/// between. Short, so a record of the next turn of the same agent is not taken for this one.
pub const GRACE_SECS: u64 = 3;

/// Whether the record's maker is the turn's agent: the verified agent id, exactly, and never an empty
/// one; or the companion's own record in the companion's turn. No name is compared.
fn made_by(r: &Record, turn: &Window) -> bool {
    (!r.agent.is_empty() && r.agent == turn.agent) || (turn.companion && r.companion && r.agent.is_empty())
}

/// The records that belong to `turn`, oldest first.
pub fn for_turn<'a>(records: &'a [Record], turn: &Window) -> Vec<&'a Record> {
    let mut mine: Vec<&Record> = records
        .iter()
        .filter(|r| made_by(r, turn))
        .filter(|r| {
            // The grace for a late record stops where the same agent's next turn starts.
            r.unix >= turn.started && turn.ended.is_none_or(|end| r.unix <= end || (r.unix <= end + GRACE_SECS && turn.next_started.is_none_or(|next| r.unix < next)))
        })
        .collect();
    mine.sort_by_key(|r| r.unix);
    mine
}

#[cfg(test)]
mod tests {
    use super::*;

    const PI1: &str = "pi:c-1";
    const PI2: &str = "pi:c-2";

    fn rec(id: &str, unix: u64, agent: &str, standing: Standing) -> Record {
        Record { id: id.into(), unix, agent: agent.into(), companion: false, standing, can_take_back: standing == Standing::Done }
    }
    fn turn(started: u64, ended: Option<u64>) -> Window {
        Window { agent: PI1.into(), companion: false, started, ended, next_started: None }
    }
    fn ids(v: Vec<&Record>) -> Vec<&str> {
        v.into_iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn the_grace_stops_at_the_same_agents_next_turn() {
        // Two turns one second apart: the first ended at 100, the second began at 101.
        let first = Window { next_started: Some(101), ..turn(50, Some(100)) };
        let second = Window { started: 101, ended: Some(120), next_started: None, ..turn(0, None) };
        let all = [rec("a", 100, PI1, Standing::Done), rec("b", 101, PI1, Standing::Done), rec("c", 102, PI1, Standing::Done)];
        assert_eq!(ids(for_turn(&all, &first)), ["a"]);
        assert_eq!(ids(for_turn(&all, &second)), ["b", "c"]);
        // With no next turn the grace still reaches a late record.
        assert_eq!(ids(for_turn(&all, &turn(50, Some(100)))), ["a", "b", "c"]);
    }

    #[test]
    fn the_right_turn_gets_its_record() {
        let all = [rec("a", 150, PI1, Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["a"]);
        assert!(for_turn(&all, &turn(300, Some(400))).is_empty(), "a later turn does not");
    }

    #[test]
    fn a_turn_with_none_has_none() {
        assert!(for_turn(&[], &turn(100, Some(200))).is_empty());
    }

    #[test]
    fn two_things_in_one_turn_come_oldest_first() {
        let all = [rec("late", 180, PI1, Standing::Done), rec("early", 120, PI1, Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["early", "late"]);
    }

    #[test]
    fn another_agents_record_is_never_shown() {
        // A second agent of the same mind, overlapping in time, is another agent.
        let all = [rec("x", 150, PI2, Standing::Done), rec("y", 150, "", Standing::Done), rec("z", 150, "pi", Standing::Done)];
        assert!(for_turn(&all, &turn(100, Some(200))).is_empty());
        let nameless = Window { agent: String::new(), companion: false, started: 100, ended: None, next_started: None };
        assert!(for_turn(&all, &nameless).is_empty(), "an empty agent matches no record, not even one with none");
    }

    #[test]
    fn a_record_with_no_verified_agent_is_shown_in_no_turn() {
        let all = [rec("a", 150, "", Standing::Done)];
        assert!(for_turn(&all, &turn(100, Some(200))).is_empty());
        let companion = Window { agent: "companion:main".into(), companion: true, started: 100, ended: Some(200), next_started: None };
        assert!(for_turn(&all, &companion).is_empty(), "not the companion's either: it did not say it was the companion");
    }

    #[test]
    fn the_companions_own_record_is_the_companions_turns_only() {
        let own = Record { companion: true, ..rec("c", 150, "", Standing::Done) };
        let companion = Window { agent: "companion:main".into(), companion: true, started: 100, ended: Some(200), next_started: None };
        assert_eq!(ids(for_turn(std::slice::from_ref(&own), &companion)), ["c"]);
        assert!(for_turn(&[own], &turn(100, Some(200))).is_empty(), "an agent's turn does not take it");
    }

    #[test]
    fn a_record_from_before_the_turn_is_not_this_turns() {
        let all = [rec("old", 99, PI1, Standing::Done)];
        assert!(for_turn(&all, &turn(100, Some(200))).is_empty());
    }

    #[test]
    fn a_record_just_after_the_turn_closed_still_is_but_a_later_one_is_not() {
        let all = [rec("near", 202, PI1, Standing::Done), rec("far", 210, PI1, Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, Some(200)))), ["near"]);
    }

    #[test]
    fn a_turn_still_running_takes_what_has_been_written_so_far() {
        let all = [rec("a", 5_000, PI1, Standing::Done)];
        assert_eq!(ids(for_turn(&all, &turn(100, None))), ["a"]);
    }

    #[test]
    fn a_record_taken_back_stays_in_its_turn_and_says_so() {
        let all = [rec("a", 150, PI1, Standing::TakenBack), rec("b", 160, PI1, Standing::Sent)];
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
