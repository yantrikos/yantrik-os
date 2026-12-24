//! Round 4: the two ends. What the summary counts and settles, what a card is made from (identities, not numbers),
//! the limits when the person swept cards away, three days and no more, an error that is not an empty answer, and
//! the order numbers the courier makes.

use super::*;
use yantrik_brain::judge::told::Row;

use super::super::wanted::{plan, Counts};

fn row(thread: &str, identity: &str, at: f64, known: bool) -> Row {
    Row { thread: thread.into(), identity: identity.into(), at: at as i64, known, plain: false, title: format!("T {identity}"), why: format!("W {identity}"), interrupt: false, dealt: false, hidden: false }
}

fn ask(generation: u64) -> Ask<'static> {
    Ask { generation, no_model: false, swept: &[] }
}

fn day(k: f64) -> f64 {
    noon() - k * 86_400.0
}

#[test]
fn the_summary_counts_the_last_three_days_its_button_settles_them_and_it_empties() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    // Five strangers on one day: three cards, two over the day's limit.
    put(&c, (0..5).map(|i| sig(&format!("s{i}"), &format!("g{i}"), Sender::Stranger)).collect());
    let w = round(&mem, &c, &p, noon());
    assert_eq!(w.cards.len(), 3);
    let more = w.more.clone().expect("two over the limit");
    assert_eq!(more.title, "2 more mails");
    assert_eq!(more.members.len(), 2);
    // A press with another rev settles nothing.
    assert!(!pressed_summary(&c, "0000", noon() + 1.0, &ask(RUN)));
    assert_eq!(want(&c, noon() + 1.0, RUN).more.as_ref().map(|m| m.members.len()), Some(2));
    // Its own button settles the mails it counted, and the summary empties; the cards stay.
    assert!(pressed_summary(&c, &more.rev, noon() + 2.0, &ask(RUN)));
    let after = want(&c, noon() + 3.0, RUN);
    assert!(after.more.is_none(), "{after:?}");
    assert_eq!(after.cards.len(), 3);
}

#[test]
fn mail_is_news_for_three_days_and_a_card_leaves_with_them_not_by_the_services_clock() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let w = round(&mem, &c, &p, noon());
    assert_eq!(w.cards.len(), 1);
    assert_eq!(want(&c, noon() + 2.9 * 86_400.0, RUN).cards.len(), 1, "still news");
    let gone = want(&c, noon() + 3.2 * 86_400.0, RUN);
    assert!(gone.cards.is_empty() && gone.more.is_none(), "{gone:?}");
}

#[test]
fn what_a_summary_stands_for_is_which_mails_not_how_many() {
    let rows = |ids: [&str; 4]| -> Vec<Row> { ids.iter().enumerate().map(|(i, id)| row(&format!("t{i}"), id, day(0.0) + i as f64, false)).collect() };
    let a = plan(&rows(["a", "b", "c", "d"]), &Counts::default(), &ask(7), noon()).more.unwrap();
    let again = plan(&rows(["a", "b", "c", "d"]), &Counts::default(), &ask(7), noon()).more.unwrap();
    // Same count over the limit (1), another mail over it: another summary.
    let other = plan(&rows(["a", "b", "c", "e"]), &Counts::default(), &ask(7), noon()).more.unwrap();
    assert_eq!(a.title, other.title, "the same number");
    assert_eq!(a.rev, again.rev);
    assert_ne!(a.members, other.members);
    assert_ne!(a.rev, other.rev, "the rev is made from the identities of the mails, not their number");
    let put_away = |ids: &[&str]| Counts { put_away: ids.iter().map(|s| s.to_string()).collect(), ..Counts::default() };
    let p1 = plan(&[], &put_away(&["x", "y"]), &ask(7), noon()).more.unwrap();
    let p2 = plan(&[], &put_away(&["x", "z"]), &ask(7), noon()).more.unwrap();
    assert_eq!(p1.title, p2.title);
    assert_ne!(p1.rev, p2.rev);
}

#[test]
fn the_generation_is_the_switchs_own_so_a_restart_changes_no_id_and_an_off_changes_every_one() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Stranger)]);
    let first = round(&mem, &c, &p, noon());
    // The process starts again: its own counter is nothing, the switch's generation is what it was.
    let restarted = turn_for(&Memory::new(), 0, RUN, &c, noon(), &[]).unwrap();
    assert_eq!(restarted.ids(), first.ids());
    // The switch went Off and On: the next generation.
    let on_again = turn_for(&Memory::new(), 0, RUN + 1, &c, noon(), &[]).unwrap();
    assert_ne!(on_again.ids(), first.ids());
}

#[test]
fn a_mail_asks_to_interrupt_by_its_own_key_which_no_rev_changes() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let first = round(&mem, &c, &p, noon());
    let regen = want(&c, noon(), RUN + 5);
    assert_ne!(first.cards[0].rev, regen.cards[0].rev);
    assert_eq!(first.cards[0].mail, regen.cards[0].mail, "the same newest mail is the same key, whatever the generation");
    put(&c, vec![sig("b", "g1", Sender::Known)]);
    let newer = round(&mem, &c, &p, noon() + 1.0);
    assert_ne!(first.cards[0].mail, newer.cards[0].mail, "a newer mail is another key, and may ask again");
}

#[test]
fn a_read_that_fails_is_not_an_empty_answer() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    assert_eq!(round(&mem, &c, &p, noon()).cards.len(), 1);
    // The agenda cannot be read.
    c.execute_batch("ALTER TABLE mail_told RENAME TO mail_told_away").unwrap();
    c.execute_batch("CREATE TABLE mail_told (x INTEGER)").unwrap();
    assert!(wanted(&c, noon(), &ask(RUN)).is_err(), "the read failed: that is an error, not no cards");
    assert!(turn_for(&mem, RUN, RUN, &c, noon(), &[]).is_none(), "the turn ends: nothing is sent, nothing is confirmed");
}

#[test]
fn cards_the_person_swept_away_take_no_place_under_the_cap() {
    // Three days of mail: 8 known and 3 others a day = 33 cards worth showing; 24 fit.
    let mut rows = Vec::new();
    for d in 0..3 {
        for i in 0..8 {
            rows.push(row(&format!("k{d}-{i}"), &format!("mk{d}-{i}"), day(d as f64) + i as f64, true));
        }
        for i in 0..3 {
            rows.push(row(&format!("s{d}-{i}"), &format!("ms{d}-{i}"), day(d as f64) + 100.0 + i as f64, false));
        }
    }
    let first = plan(&rows, &Counts::default(), &ask(1), noon());
    assert_eq!(first.cards.len(), MAX_CARDS);
    assert_eq!(first.more.as_ref().unwrap().members.len(), 33 - MAX_CARDS);
    let swept: Vec<String> = first.cards.iter().take(5).map(|c| c.id()).collect();
    let second = plan(&rows, &Counts::default(), &Ask { generation: 1, no_model: false, swept: &swept }, noon());
    assert_eq!(second.cards.len(), MAX_CARDS + 5, "five swept ones stay in the set, and five more show");
    for id in &swept {
        assert!(second.ids().contains(id), "a swept card is still wanted, so that it is not made again");
    }
    assert_eq!(second.more.as_ref().unwrap().members.len(), 33 - MAX_CARDS - 5);
}

#[test]
fn the_courier_makes_orders_that_only_grow_and_learns_from_a_refusal() {
    let mut courier = Courier::new();
    let a = courier.order(3, 1_000);
    let back = courier.order(3, 400);
    assert!(back > a, "a clock set back changes nothing: {a:?} {back:?}");
    let next_generation = courier.order(4, 1);
    assert!(next_generation > back);
    // The service says it has taken a newer one: the next order is above it.
    let want = Wanted::default();
    let refused: Result<serde_json::Value, String> = Ok(serde_json::json!({ "complete": false, "refused": "older", "last": [4, 9_000_000] }));
    assert!(!courier.answered(&want, &refused));
    assert!(courier.due(&want), "refused: it is sent again");
    assert!(courier.order(3, 5) > (4, 9_000_000));
    // What it said was swept is kept, for the cap.
    let ok: Result<serde_json::Value, String> = Ok(serde_json::json!({ "held": [], "swept": ["mail:aa-bb"], "complete": true }));
    assert!(courier.answered(&want, &ok));
    assert_eq!(courier.swept(), ["mail:aa-bb".to_string()]);
    courier.forget();
    assert!(courier.swept().is_empty() && courier.due(&want));
}
