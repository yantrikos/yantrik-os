//! What the companion's stores log when they make something with a name the person gave: the id and the counts, never the name (#2174).

use rusqlite::Connection;

const MARK: &str = "ZZMARKERZZ";

fn caught<'a>(lines: &'a [String], words: &str) -> &'a String {
    lines.iter().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no line said `{words}`: {lines:?}"))
}

#[test]
fn a_task_queued_is_logged_by_its_id_and_not_its_title() {
    let conn = Connection::open_in_memory().unwrap();
    crate::task_queue::TaskQueue::ensure_table(&conn);
    let (id, lines) = yantrik_log_catch::logged(|| crate::task_queue::TaskQueue::enqueue(&conn, &format!("{MARK} call the dentist"), "d", 2, "user"));
    let id = id.unwrap();
    assert!(caught(&lines, "Task queued").contains(&id), "the id stays: {lines:?}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}

#[test]
fn a_recipe_created_is_logged_by_its_id_and_not_its_name() {
    let conn = Connection::open_in_memory().unwrap();
    crate::recipe::RecipeStore::ensure_tables(&conn);
    let (id, lines) = yantrik_log_catch::logged(|| crate::recipe::RecipeStore::create(&conn, &format!("{MARK} my morning"), "d", &[], None));
    assert!(caught(&lines, "Recipe created").contains(&id), "the id stays: {lines:?}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}

#[test]
fn a_scheduled_task_is_logged_by_its_id_and_not_its_label() {
    let conn = Connection::open_in_memory().unwrap();
    crate::scheduler::Scheduler::ensure_table(&conn);
    let (id, lines) = yantrik_log_catch::logged(|| {
        crate::scheduler::Scheduler::create(&conn, &format!("{MARK} water the plants"), "d", "interval", Some(60), None, 1.0e9, Some(1), 0.5, None, &serde_json::json!({}))
    });
    assert!(caught(&lines, "Scheduled task created").contains(&id), "the id stays: {lines:?}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}
