use yantrik_brain::agenda::{store, Switches};
use crate::Adapter;

use crate::fake::*;
use crate::pump::{pump, Budget, Run, Step, Stop};
use yantrik_brain::ingest::CommitGate;

const ONE: Budget = Budget { batches: 10, sync_due: true, deadline: None, describe: true };

fn three() -> Fake {
    Fake::holding(vec![sig("a", "g1"), sig("b", "g1"), sig("c", "g2")])
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// 2. A crash after the commit and before the ack: the same three come back and settle.
#[test]
fn a_lost_acknowledgement_means_the_same_signals_come_again_and_change_nothing() {
    let c = mem();
    let f = three();
    f.drop_ack.set(true);
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!(r.stop, Stop::Failed(Step::Ack));
    assert_eq!((r.taken, r.acked), (3, 0));
    assert_eq!(f.held_identities(), ids(&["a", "b", "c"]), "nothing was settled");
    let before = dump_all(&c);
    assert_eq!(count(&c, "agenda"), 2);
    // Something the person did between the two pumps must survive the second.
    let e = store::find(&c, "mail", &yantrik_brain::ingest::mail::source_id("mail/acct", "g1")).unwrap().unwrap();
    store::mark_surfaced(&c, e.id, NOW + 1.0).unwrap();
    let before_touch = dump_all(&c);
    f.drop_ack.set(false);
    let r = pump(&c, NOW + 900.0, ON, &f, ONE);
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, Stop::Empty));
    assert!(f.held.borrow().is_empty());
    assert_eq!(dump_all(&c), before_touch, "same entries, same state, same counters");
    assert_ne!(before, before_touch);
}

/// 3. A repeated ack is harmless; a signal already taken is acknowledged and changes nothing.
#[test]
fn a_repeated_ack_is_harmless_and_a_taken_signal_is_settled_without_a_change() {
    let c = mem();
    let f = three();
    assert_eq!(pump(&c, NOW, ON, &f, ONE).acked, 3);
    assert_eq!(f.ack(&ids(&["a", "b", "c"])).unwrap(), 0, "a second ack settles nothing and is no error");
    let before = dump_all(&c);
    f.held.borrow_mut().push(sig("a", "g1"));
    let r = pump(&c, NOW + 60.0, ON, &f, ONE);
    assert_eq!((r.taken, r.acked, r.stop), (1, 1, Stop::Empty));
    assert!(f.held.borrow().is_empty());
    assert_eq!(dump_all(&c), before);
}

/// 6. Private mode or the Brain switch off: nothing written, nothing acknowledged, and the
/// adapter still holds its signals; it was not even asked.
#[test]
fn private_mode_and_the_brain_switch_leave_the_adapter_holding_everything() {
    for sw in [Switches { private: true, enabled: true }, Switches { private: false, enabled: false }] {
        let c = mem();
        let before = dump_all(&c);
        let f = three();
        let r = pump(&c, NOW, sw, &f, ONE);
        assert_eq!((r.stop, r.taken, r.acked, r.batches), (Stop::Switches, 0, 0, 0));
        assert_eq!(f.held_identities(), ids(&["a", "b", "c"]));
        assert_eq!((f.describes.get(), f.syncs.get(), f.pendings.get(), f.acks.get()), (0, 0, 0, 0));
        assert_eq!(dump_all(&c), before);
    }
}

/// 7. A disabled adapter is asked neither to sync nor for what is pending.
#[test]
fn a_disabled_adapter_is_neither_synced_nor_asked_for_pending() {
    let c = mem();
    let f = three();
    f.enabled.set(false);
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!(r.stop, Stop::Disabled);
    assert_eq!((f.syncs.get(), f.pendings.get(), f.acks.get()), (0, 0, 0));
    assert_eq!(count(&c, "signals_taken"), 0);
}

/// 11. The budget: 500 signals and 3 batches take 150; the next pump goes on from there.
#[test]
fn the_budget_of_batches_bounds_a_pump_and_the_next_one_continues() {
    let c = mem();
    let f = Fake::holding((0..500).map(|i| sig(&format!("m{i:03}"), &format!("g{}", i % 7))).collect());
    let budget = Budget { batches: 3, sync_due: false, deadline: None, describe: true };
    let r = pump(&c, NOW, ON, &f, budget);
    assert_eq!((r.stop, r.batches, r.taken, r.acked), (Stop::Budget, 3, 150, 150));
    assert_eq!(f.held.borrow().len(), 350);
    assert_eq!(count(&c, "signals_taken"), 150);
    assert_eq!(f.syncs.get(), 0, "not due, so not synced");
    let r = pump(&c, NOW + 60.0, ON, &f, budget);
    assert_eq!((r.taken, f.held.borrow().len(), count(&c, "signals_taken")), (150, 200, 300));
    assert_eq!(f.held.borrow()[0].identity, "m300");
}

#[test]
fn sync_runs_when_due_and_the_pump_ends_when_nothing_is_pending() {
    let c = mem();
    let f = three();
    let r = pump(&c, NOW, ON, &f, ONE);
    assert!(r.synced);
    assert_eq!((f.syncs.get(), r.batches, r.stop), (1, 1, Stop::Empty));
    assert_eq!(f.pendings.get(), 2, "the second ask found it empty");
}

/// Only what `take` returned is acknowledged.
#[test]
fn only_what_the_ingestion_returned_is_acknowledged() {
    struct Meddler(Fake);
    impl crate::Adapter for Meddler {
        fn describe(&self) -> crate::Result<crate::Described> { self.0.describe() }
        fn sync(&self) -> crate::Result<crate::Synced> { self.0.sync() }
        fn pending(&self, l: usize) -> crate::Result<crate::Pending> { self.0.pending(l) }
        fn ack(&self, ids: &[String]) -> crate::Result<usize> {
            assert_eq!(ids, ["a".to_string(), "b".to_string()], "exactly the taken ones, in order");
            self.0.ack(ids)
        }
    }
    let c = mem();
    let m = Meddler(Fake::holding(vec![sig("a", "g"), sig("b", "g"), sig("a", "g")]));
    let r = pump(&c, NOW, ON, &m, Budget { batches: 1, sync_due: false, deadline: None, describe: true });
    assert_eq!(r.taken, 2, "the repeated identity is named once");
}

#[test]
fn a_failed_write_acknowledges_nothing() {
    let c = mem();
    c.execute_batch("CREATE TRIGGER boom BEFORE INSERT ON agenda_evidence BEGIN SELECT RAISE(ABORT, 'x'); END;").unwrap();
    let f = three();
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Failed(Step::Take), 0, 0));
    assert_eq!(f.acks.get(), 0);
    assert_eq!(f.held.borrow().len(), 3);
    assert_eq!((count(&c, "signals_taken"), count(&c, "agenda")), (0, 0));
}

/// Review 1: a time that is not a number writes nothing, returns nothing, and is never acknowledged.
#[test]
fn a_time_that_is_not_a_number_writes_nothing_and_the_adapter_keeps_its_signals() {
    let c = mem();
    let f = three();
    let r = pump(&c, f64::NAN, ON, &f, ONE);
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Failed(Step::Take), 0, 0));
    assert_eq!(f.acks.get(), 0);
    assert_eq!(f.held.borrow().len(), 3);
    assert_eq!(dump_all(&c).iter().map(|(_, rows)| rows.len()).sum::<usize>(), 0);
}

/// Review 1: a write that is skipped without being a duplicate is not "already taken".
#[test]
fn a_skipped_write_is_an_error_and_rolls_the_whole_batch_back() {
    let c = mem();
    c.execute_batch("CREATE TRIGGER skip BEFORE INSERT ON signals_taken WHEN NEW.identity = 'b' BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    let f = three();
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Failed(Step::Take), 0, 0));
    assert_eq!(f.acks.get(), 0);
    assert_eq!((count(&c, "signals_taken"), count(&c, "agenda"), count(&c, "agenda_evidence")), (0, 0, 0));
}

/// Review 2: an unreadable item is counted and left; the rest is taken. All unreadable stops.
#[test]
fn an_unreadable_item_does_not_hold_up_the_rest() {
    let c = mem();
    let f = Fake::holding(vec![sig("a", "g"), sig("b", "g")]);
    f.unreadable.set(1);
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!((r.taken, r.acked, r.unreadable), (2, 2, 1));
    assert_eq!(r.stop, Stop::Failed(Step::Pending), "what is left cannot be read");
    let g = Fake::holding(vec![]);
    g.unreadable.set(3);
    let r = pump(&c, NOW, ON, &g, ONE);
    assert_eq!((r.stop, r.unreadable, g.pendings.get()), (Stop::Failed(Step::Pending), 3, 1));
}

/// Review 3: an ack that settles none of a batch stops; one that settles some goes on.
#[test]
fn an_ack_that_settles_nothing_stops_and_a_partial_one_goes_on() {
    let c = mem();
    let f = three();
    f.settle_none.set(true);
    let r = pump(&c, NOW, ON, &f, ONE);
    assert_eq!((r.stop, r.batches, f.pendings.get()), (Stop::Failed(Step::Ack), 1, 1));
    f.settle_none.set(false);
    assert_eq!(pump(&c, NOW + 1.0, ON, &f, ONE).stop, Stop::Empty);
    let c = mem();
    let f = Fake::holding((0..120).map(|i| sig(&format!("m{i:03}"), "g")).collect());
    let r = pump(&c, NOW, ON, &f, Budget { batches: 5, sync_due: false, deadline: None, describe: true });
    assert_eq!((r.acked, r.stop), (120, Stop::Empty));
}

/// Round 3: a write to `agenda` or `agenda_evidence` that does nothing fails the batch whole.
#[test]
fn an_ignored_write_to_the_agenda_or_its_evidence_fails_the_batch_and_acks_nothing() {
    for table in ["agenda", "agenda_evidence"] {
        let c = mem();
        c.execute_batch(&format!("CREATE TRIGGER skip BEFORE INSERT ON {table} BEGIN SELECT RAISE(IGNORE); END;")).unwrap();
        let f = three();
        let r = pump(&c, NOW, ON, &f, ONE);
        assert_eq!((r.stop, r.taken, r.acked), (Stop::Failed(Step::Take), 0, 0), "{table}");
        assert_eq!(f.acks.get(), 0, "{table}");
        assert_eq!(f.held.borrow().len(), 3);
        assert_eq!(dump_all(&c).iter().map(|(_, rows)| rows.len()).sum::<usize>(), 0, "{table}: nothing in any table");
    }
}

/// Round 3: the fake settles one of each batch; the pump goes on, the next batch offers the rest,
/// and the totals add up.
#[test]
fn a_partial_acknowledgement_carries_on_and_the_totals_add_up() {
    let c = mem();
    let f = Fake::holding((0..5).map(|i| sig(&format!("m{i}"), "g")).collect());
    f.settle_at_most.set(Some(1));
    let r = pump(&c, NOW, ON, &f, Budget { batches: 10, sync_due: false, deadline: None, describe: true });
    assert_eq!((r.batches, r.acked, r.stop), (5, 5, Stop::Empty));
    assert_eq!(r.taken, 5 + 4 + 3 + 2 + 1, "each batch offers the rest again");
    assert!(f.held.borrow().is_empty());
    assert_eq!((count(&c, "signals_taken"), count(&c, "agenda"), count(&c, "agenda_evidence")), (5, 1, 5));
    let r = pump(&c, NOW + 1.0, ON, &f, Budget { batches: 2, sync_due: false, deadline: None, describe: true });
    assert_eq!((r.batches, r.stop), (0, Stop::Empty));
}

/// A deadline: a step that calls the adapter is not begun unless a whole call fits before it, so
/// the pump returns by the deadline with its own stop, and a later pump carries on.
#[test]
fn a_deadline_stops_the_pump_before_it_is_late_and_the_next_one_carries_on() {
    use crate::pump::Deadline;
    use std::time::{Duration, Instant};
    let c = mem();
    let f = three();
    f.delay.set(Duration::from_millis(90));
    let call = Duration::from_millis(100);
    let started = Instant::now();
    let budget = Budget { batches: 10, sync_due: false, deadline: Some(Deadline { at: started + Duration::from_millis(200), call }), describe: true };
    let r = pump(&c, NOW, ON, &f, budget);
    assert_eq!(r.stop, Stop::Deadline);
    assert!(started.elapsed() < Duration::from_millis(260), "returned by the deadline: {:?}", started.elapsed());
    assert_eq!(f.held_identities().len(), 3, "nothing was acknowledged");
    f.delay.set(Duration::ZERO);
    let r = pump(&c, NOW + 60.0, ON, &f, ONE);
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, Stop::Empty));
    // A deadline already past: the adapter is not asked at all.
    let g = three();
    let past = Budget { batches: 10, sync_due: true, deadline: Some(Deadline { at: Instant::now(), call }), describe: true };
    assert_eq!(pump(&c, NOW, ON, &g, past).stop, Stop::Deadline);
    assert_eq!((g.describes.get(), g.pendings.get()), (0, 0));
}

/// A pump that leaves `describe` out spends no call on it; one that cannot fit the acknowledgement
/// takes nothing, so what it took is never left unsettled for want of time.
#[test]
fn a_pump_without_describe_asks_none_and_takes_only_what_it_can_acknowledge() {
    use crate::pump::Deadline;
    use std::time::{Duration, Instant};
    let c = mem();
    let f = three();
    let budget = Budget { batches: 10, sync_due: false, deadline: None, describe: false };
    assert_eq!(pump(&c, NOW, ON, &f, budget).stop, Stop::Empty);
    assert_eq!(f.describes.get(), 0);
    // Room for the listing and no more: nothing is taken, nothing is in the agenda.
    let g = three();
    g.delay.set(Duration::from_millis(60));
    let call = Duration::from_millis(100);
    let d = mem();
    let budget = Budget { batches: 10, sync_due: false, deadline: Some(Deadline { at: Instant::now() + Duration::from_millis(150), call }), describe: false };
    let r = pump(&d, NOW, ON, &g, budget);
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Deadline, 0, 0));
    assert_eq!(count(&d, "agenda"), 0);
}

/// A pump told it may no longer act asks nothing more, takes nothing more and drops what it held. A batch it had
/// taken and not acknowledged when the reset came is offered again by the adapter, and `take` ignores what is
/// already in the agenda: the next pump settles it and the agenda is exactly what one pump would have made.
#[test]
fn a_cancelled_pump_drops_what_it_holds_and_the_batch_it_took_is_offered_again_and_changes_nothing() {
    use crate::pump::pump_with;
    use std::cell::Cell;
    let c = mem();
    let f = three();
    let asked = Cell::new(0);
    // `still` is asked: at the start, before the carry's ack, before pending, before take, and (the fifth time)
    // before the ack of what was taken.
    let still = || {
        asked.set(asked.get() + 1);
        asked.get() < 5
    };
    let mut owed = vec!["carried-before".to_string()];
    let budget = Budget { batches: 10, sync_due: false, deadline: None, describe: false };
    // The carry is acknowledged first: fine, it names nothing the fake holds, and settles nothing.
    let r = pump_with(&c, NOW, ON, &f, budget, &mut owed, &Gone(still));
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Cancelled, 3, 0));
    assert!(owed.is_empty(), "what it held is dropped, not carried");
    assert_eq!(f.held_identities().len(), 3, "nothing was acknowledged");
    let after_first = dump_all(&c);
    assert_eq!(count(&c, "agenda"), 2);
    // Never asked again once it said no.
    let g = three();
    let r = pump_with(&c, NOW, ON, &g, budget, &mut Vec::new(), &Gone(|| false));
    assert_eq!((r.stop, g.pendings.get(), g.acks.get(), g.describes.get()), (Stop::Cancelled, 0, 0, 0));
    // The next pump is offered the same three, `take` ignores them, and they are settled.
    let r = pump(&c, NOW, ON, &f, budget);
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, Stop::Empty));
    assert_eq!(dump_all(&c), after_first, "the agenda is what the first pump made, once");
}

/// A run whose `still` is a closure of the test's; its commits always run.
struct Gone<F: Fn() -> bool>(F);

impl<F: Fn() -> bool> CommitGate for Gone<F> {
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool> {
        commit().map(|()| true)
    }
}

impl<F: Fn() -> bool> Run for Gone<F> {
    fn still(&self) -> bool {
        (self.0)()
    }
    fn watcher(&self) -> Box<dyn Fn() -> bool> {
        Box::new(|| true)
    }
}

/// A run that refuses the commit (a reset landed between the check and the commit) or lets it through.
struct Gate(std::cell::Cell<bool>);

impl CommitGate for Gate {
    fn commit(&self, commit: &mut dyn FnMut() -> rusqlite::Result<()>) -> rusqlite::Result<bool> {
        if self.0.get() {
            commit().map(|()| true)
        } else {
            Ok(false)
        }
    }
}

impl Run for Gate {
    fn still(&self) -> bool {
        true
    }
    fn watcher(&self) -> Box<dyn Fn() -> bool> {
        Box::new(|| true)
    }
}

/// 1 (round 5). A commit the gate refuses writes nothing: no agenda row, no `signals_taken`, nothing acknowledged,
/// nothing carried. A commit the gate lets through is whole: the rows and the pump's own count agree.
#[test]
fn a_refused_commit_writes_nothing_and_a_permitted_one_is_whole() {
    use crate::pump::pump_with;
    let budget = Budget { batches: 10, sync_due: false, deadline: None, describe: false };
    let c = mem();
    let f = three();
    let mut owed = Vec::new();
    let r = pump_with(&c, NOW, ON, &f, budget, &mut owed, &Gate(std::cell::Cell::new(false)));
    assert_eq!((r.stop, r.taken, r.acked), (Stop::Cancelled, 0, 0));
    assert_eq!((count(&c, "agenda"), count(&c, "signals_taken"), count(&c, "agenda_evidence")), (0, 0, 0));
    assert!(owed.is_empty() && f.acks.get() == 0 && f.held_identities().len() == 3);
    let r = pump_with(&c, NOW, ON, &f, budget, &mut owed, &Gate(std::cell::Cell::new(true)));
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, Stop::Empty));
    assert_eq!((count(&c, "signals_taken") as usize, count(&c, "agenda") as usize), (r.taken, 2), "rows and the pump's count agree");
}

/// 2 (round 5). A take that panics leaves the connection's wait and this thread's deadline as they were, and the
/// next bounded take behaves.
#[test]
fn a_take_that_unwinds_puts_the_connections_wait_and_the_deadline_back() {
    use crate::pump::{pump_with, Deadline};
    use std::time::{Duration, Instant};
    let c = mem();
    c.busy_timeout(Duration::from_millis(1234)).unwrap();
    let budget = || Budget { batches: 3, sync_due: false, deadline: Some(Deadline { at: Instant::now() + Duration::from_secs(30), call: Duration::from_millis(1) }), describe: false };
    // One identity under two namespaces in a batch: the ingestion's own debug assertion panics.
    let mut a = sig("same", "g1");
    let mut b = sig("same", "g2");
    a.namespace = "mail/one".into();
    b.namespace = "mail/two".into();
    let bad = Fake::holding(vec![a, b]);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pump_with(&c, NOW, ON, &bad, budget(), &mut Vec::new(), &crate::pump::Whole)));
    assert!(unwound.is_err(), "the take panicked");
    let wait: i64 = c.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
    assert_eq!(wait, 1234, "the connection's own wait is back");
    assert!(!crate::pump::take_deadline_set(), "and no deadline is left on the thread");
    // The next bounded take behaves.
    let f = three();
    let r = pump_with(&c, NOW, ON, &f, budget(), &mut Vec::new(), &crate::pump::Whole);
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, Stop::Empty));
    assert_eq!(c.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap(), 1234);
}
