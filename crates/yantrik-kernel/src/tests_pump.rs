use yantrik_brain::agenda::{store, Switches};
use crate::Adapter;

use crate::fake::*;
use crate::pump::{pump, Budget, Step, Stop};

const ONE: Budget = Budget { batches: 10, sync_due: true };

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
    let e = store::find(&c, "mail", "g1").unwrap().unwrap();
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
    let budget = Budget { batches: 3, sync_due: false };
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
        fn pending(&self, l: usize) -> crate::Result<Vec<yantrik_brain::ingest::Signal>> { self.0.pending(l) }
        fn ack(&self, ids: &[String]) -> crate::Result<usize> {
            assert_eq!(ids, ["a".to_string(), "b".to_string()], "exactly the taken ones, in order");
            self.0.ack(ids)
        }
    }
    let c = mem();
    let m = Meddler(Fake::holding(vec![sig("a", "g"), sig("b", "g"), sig("a", "g")]));
    let r = pump(&c, NOW, ON, &m, Budget { batches: 1, sync_due: false });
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
