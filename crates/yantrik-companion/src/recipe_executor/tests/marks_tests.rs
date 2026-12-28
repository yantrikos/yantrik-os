//! A run's marks live as long as its run (#2049, web 3a, round 3): kept with the saved run, by name, one record for each run.

use super::*;
use crate::recipe_marks::EARLIER_RUN;

fn marks(name: &str) -> RunMarks {
    RunMarks { read: vec![name.into()], outside: vec![name.into()] }
}

/// A reviewer then a writer: the writer's first word must be told what the reviewer read.
fn two_agents() -> [RecipeStep; 2] {
    [agent("reviewer", "Read the mail", "a"), agent("writer", "Write it up: {{a}}", "b")]
}

/// The reviewer read a mail while it worked (the shell's record of it, in memory). The shell then restarts: its record is gone and
/// the reviewer's answer is in its saved session. The writer's first word still has what the reviewer read, from the saved run.
#[test]
fn what_a_run_read_is_told_to_the_next_agent_after_the_shell_restarted() {
    let mut desk = Desk::new();
    desk.hands().says("reviewer", vec![AgentPoll::Working]);
    let id = desk.start_allowed(&two_agents());
    desk.hands().agent_marks.insert("pi:c-0001".into(), marks("email.search"));
    desk.tick();
    desk.tick();
    assert_eq!(desk.hands().roles(), ["reviewer"], "the writer waits for the answer");
    let saved = RecipeStore::get_vars(&desk.conn, &id);
    let kept = saved.get(MARKS_VAR).expect("the run keeps its marks");
    assert_eq!(kept, &marks("email.search").to_value(), "names only: {kept}");

    // The shell came back: no record of the run in memory, and the reviewer's answer is in its saved session.
    let mut after = Hands::default();
    after.agents.insert("pi:c-0001".into(), (id.clone(), AgentPoll::Answered("It says: ship it.".into())));
    desk.hands = Some(after);
    desk.tick();
    desk.tick();
    assert_eq!(desk.hands().roles(), ["writer"], "the next step started");
    assert_eq!(desk.hands().held_at_start, [marks("email.search")], "and its first word had what the reviewer read");
}

/// A run saved before the field was kept, with agents in it, is read as marked: the writer is told it.
#[test]
fn a_saved_run_without_the_field_is_marked_for_the_next_agent() {
    let mut desk = Desk::new();
    desk.hands().says("reviewer", vec![AgentPoll::Working]);
    let id = desk.start_allowed(&two_agents());
    desk.tick();
    desk.tick();
    RecipeStore::delete_var(&desk.conn, &id, MARKS_VAR);
    let mut after = Hands::default();
    after.agents.insert("pi:c-0001".into(), (id.clone(), AgentPoll::Answered("done".into())));
    desk.hands = Some(after);
    desk.tick();
    desk.tick();
    assert_eq!(desk.hands().held_at_start.len(), 1);
    let told = &desk.hands().held_at_start[0];
    assert!(told.read == [EARLIER_RUN] && told.outside == [EARLIER_RUN], "{told:?}");
    let kept = RecipeStore::get_vars(&desk.conn, &id);
    assert!(kept.get(MARKS_VAR).is_some_and(|m| m.to_string().contains(EARLIER_RUN)), "and it is marked from then on: {kept:?}");
}

/// A run with no agent before it has read nothing: nothing is told, and a first agent's start is not marked.
#[test]
fn a_run_with_no_agent_before_it_holds_nothing() {
    let mut desk = Desk::new();
    let id = desk.start_allowed(&[agent("reviewer", "Read", "a")]);
    run(&mut desk, &id, 20);
    assert_eq!(desk.hands().held_at_start, [RunMarks::default()]);
    assert_eq!(RecipeStore::get_vars(&desk.conn, &id).get(MARKS_VAR), Some(&RunMarks::default().to_value()), "known, and empty");
}

/// An agent that fails brings its marks back with its reason: the run keeps them.
#[test]
fn a_failed_agent_gives_its_marks_back_with_its_reason() {
    let mut desk = Desk::new();
    desk.hands().says("reviewer", vec![AgentPoll::Failed("its turn was stopped".into())]);
    let id = desk.start_allowed(&two_agents());
    desk.hands().agent_marks.insert("pi:c-0001".into(), marks("notes.read_notes"));
    run(&mut desk, &id, 20);
    let r = RecipeStore::get(&desk.conn, &id).unwrap();
    assert_eq!(r.status, RecipeStatus::Failed);
    assert!(r.error_message.as_deref().is_some_and(|m| m.ends_with("did not answer: its turn was stopped")), "{:?}", r.error_message);
    assert_eq!(RecipeStore::get_vars(&desk.conn, &id).get(MARKS_VAR), Some(&marks("notes.read_notes").to_value()));
}

/// A recipe run again is a run of its own: what the first run read is not told to the second's agents, and piles up nowhere.
#[test]
fn two_runs_of_one_recipe_keep_marks_of_their_own() {
    let mut desk = Desk::new();
    let first = desk.start_allowed(&[agent("reviewer", "Read", "a")]);
    desk.hands().agent_marks.insert("pi:c-0001".into(), marks("email.search"));
    run(&mut desk, &first, 20);
    assert_eq!(desk.status(&first).0, RecipeStatus::Done);
    assert_eq!(RecipeStore::get_vars(&desk.conn, &first).get(MARKS_VAR), Some(&marks("email.search").to_value()));

    let (_, second) = RecipeStore::start_run(&desk.conn, &first, None).expect("a second run");
    assert_ne!(second, first, "a run of its own");
    RecipeStore::allow_agents(&desk.conn, &second, &crate::recipe::Leave::new("the person, in a test", None));
    run(&mut desk, &second, 20);
    assert_eq!(desk.hands().held_at_start.len(), 2, "both ran");
    assert_eq!(desk.hands().held_at_start[1], RunMarks::default(), "the second run's agent is told nothing of the first's");
    assert_eq!(RecipeStore::get_vars(&desk.conn, &second).get(MARKS_VAR), Some(&RunMarks::default().to_value()));
    assert_eq!(RecipeStore::get_vars(&desk.conn, &first).get(MARKS_VAR), Some(&marks("email.search").to_value()), "and the first keeps its own");
}
