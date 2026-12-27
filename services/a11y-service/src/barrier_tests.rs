//! The reader is behind until it has read the barrier's return (#1257 round 12, P3).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::sync_channel;
use std::sync::Arc;

use super::*;
use crate::signals::{drive, Tally, WINDOW_EVENTS};

type Item = (zbus::Result<zbus::Message>, bool);

fn signal(member: &str) -> zbus::Message {
    zbus::Message::signal("/org/a11y/atspi/accessible/7", WINDOW_EVENTS, member)
        .sender(":1.9")
        .build(&())
        .expect("a signal")
}

fn call() -> zbus::Message {
    zbus::Message::method_call("/org/freedesktop/DBus", "Ping").build(&()).expect("a call")
}

/// The return to `call`, from the bus.
fn returned(call: &zbus::Message) -> zbus::Message {
    returned_by(call, crate::signals::BUS)
}

fn returned_by(call: &zbus::Message, sender: &str) -> zbus::Message {
    zbus::Message::method_return(&call.header()).sender(sender).build(&()).expect("a return")
}

/// A reader over scripted messages. `ping` hands out serials and keeps the calls it made, so a
/// script can answer them. `seen` is called as each item is asked for, with the number asked.
struct Rig {
    tally: Arc<Tally>,
    calls: Rc<RefCell<Vec<zbus::Message>>>,
}

impl Rig {
    fn new() -> Self {
        Self { tally: Arc::new(Tally::default()), calls: Rc::default() }
    }

    fn run(&self, queue: usize, items: impl Iterator<Item = Item>) -> usize {
        let calls = Rc::clone(&self.calls);
        let mut ping = move || {
            let message = call();
            let serial = message.primary_header().serial_num();
            calls.borrow_mut().push(message);
            Some(serial)
        };
        let (tx, rx) = sync_channel(queue);
        drive(items, &mut ping, tx, Arc::clone(&self.tally));
        rx.try_iter().count()
    }

    fn behind(&self) -> bool {
        self.tally.behind.load(Ordering::SeqCst)
    }
}

fn tight(message: zbus::Message) -> Item {
    (Ok(message), true)
}

fn slow(message: zbus::Message) -> Item {
    (Ok(message), false)
}

#[test]
fn ordinary_traffic_is_never_behind() {
    let rig = Rig::new();
    // Three bursts of fifteen, each after a quiet read: a run never reaches the limit.
    let items = (0..3).flat_map(|_| std::iter::once(slow(signal("Create"))).chain((0..RUN - 2).map(|_| tight(signal("Create")))));
    rig.run(1000, items);
    assert!(!rig.behind());
    assert!(rig.calls.borrow().is_empty(), "no barrier was sent");
}

/// The promise: after the reader has been behind, nothing says whole until the signal queued
/// behind the backlog is counted.
#[test]
fn behind_is_not_cleared_before_the_signal_queued_behind_the_backlog_is_counted() {
    let rig = Rig::new();
    let (tally, calls) = (Arc::clone(&rig.tally), Rc::clone(&rig.calls));
    let step = Cell::new(0usize);
    let flood = RUN as usize;
    let script = move || -> Option<Item> {
        let n = step.get();
        step.set(n + 1);
        let whole = |tally: &Tally| !tally.behind.load(Ordering::SeqCst) && tally.unlearned.load(Ordering::SeqCst) == 0;
        match n {
            // The backlog, then the dialog's create, still behind it.
            n if n < flood => Some(tight(signal("Focus"))),
            n if n == flood => {
                // The dialog's create is still unread, so nothing counts it yet.
                assert!(!whole(&tally), "never whole while the dialog's create is not counted");
                Some(tight(signal("Create")))
            }
            // The return, behind everything.
            n if n == flood + 1 => {
                assert!(!whole(&tally), "not whole before the barrier came back, with the dialog's create read");
                let first = calls.borrow()[0].clone();
                Some(tight(returned(&first)))
            }
            _ => None,
        }
    };
    rig.run(1000, std::iter::from_fn(script));
    assert_eq!(rig.calls.borrow().len(), 1, "one barrier for one backlog");
    assert!(!rig.behind(), "caught up once the return was read");
    assert_eq!(rig.tally.unlearned.load(Ordering::SeqCst), 1, "the dialog's create was counted before that");
}

#[test]
fn behind_is_set_mid_flood_and_stays_when_the_backlog_ends_without_the_return() {
    let rig = Rig::new();
    let tally = Arc::clone(&rig.tally);
    let items = (0..RUN).map(|_| tight(signal("Focus"))).chain([slow(signal("Focus"))]);
    rig.run(1000, items);
    assert!(tally.behind.load(Ordering::SeqCst), "the backlog ending is not the barrier coming back");
    assert_eq!(rig.calls.borrow().len(), 1);
}

#[test]
fn a_bus_that_never_answers_sends_one_barrier_and_stays_behind() {
    let rig = Rig::new();
    rig.run(1000, (0..10 * RUN).map(|_| tight(signal("Focus"))));
    assert!(rig.behind());
    assert_eq!(rig.calls.borrow().len(), 1, "one in flight");
}

#[test]
fn a_flood_that_goes_on_after_the_barrier_gets_a_new_one() {
    let rig = Rig::new();
    let calls = Rc::clone(&rig.calls);
    let n = Cell::new(0usize);
    let script = move || -> Option<Item> {
        let at = n.get();
        n.set(at + 1);
        match at {
            at if at < 2 * RUN as usize => Some(tight(signal("Focus"))),
            // The first barrier's return, while the flood is still going.
            at if at == 2 * RUN as usize => Some(tight(returned(&calls.borrow()[0].clone()))),
            _ => None,
        }
    };
    rig.run(1000, std::iter::from_fn(script));
    assert_eq!(rig.calls.borrow().len(), 2, "behind again, so a new barrier");
    assert!(rig.behind(), "and still behind, until the new one comes back");
}

#[test]
fn a_return_that_is_not_the_barriers_clears_nothing() {
    let rig = Rig::new();
    let other = returned(&call());
    let items = (0..RUN).map(|_| tight(signal("Focus"))).chain([tight(other)]);
    rig.run(1000, items);
    assert!(rig.behind());
}

/// A stranger that guesses the barrier's serial and answers it first does not end the mark: only
/// the bus's own return does.
#[test]
fn a_forged_return_with_the_barriers_serial_clears_nothing() {
    let rig = Rig::new();
    let calls = Rc::clone(&rig.calls);
    let n = Cell::new(0usize);
    let script = move || -> Option<Item> {
        let at = n.get();
        n.set(at + 1);
        match at {
            at if at < RUN as usize => Some(tight(signal("Focus"))),
            at if at == RUN as usize => Some(tight(returned_by(&calls.borrow()[0].clone(), ":1.9"))),
            _ => None,
        }
    };
    rig.run(1000, std::iter::from_fn(script));
    assert!(rig.behind(), "a return from a peer is not the bus's");
    assert_eq!(rig.calls.borrow().len(), 1);
}

#[test]
fn a_drop_is_behind() {
    let rig = Rig::new();
    rig.run(1, (0..3).map(|_| slow(signal("Create"))));
    assert!(rig.behind(), "two were dropped with the queue full");
    assert_eq!(rig.calls.borrow().len(), 1);
}

/// What the iterator really sees on a real bus: the barrier's return, in order behind a signal
/// sent before it.
#[test]
fn a_real_bus_returns_the_barrier_to_the_iterator_behind_what_was_sent_before_it() {
    let output = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(std::process::Stdio::piped()).spawn();
    let Ok(mut daemon) = output else { return };
    let mut address = String::new();
    {
        use std::io::BufRead;
        let stdout = daemon.stdout.take().expect("piped");
        std::io::BufReader::new(stdout).read_line(&mut address).expect("an address");
    }
    let kinds = zbus::block_on(async {
        let connect = |address: String| async move {
            zbus::connection::Builder::address(address.trim()).build().await.expect("a connection")
        };
        let (reader, sender) = (connect(address.clone()).await, connect(address.clone()).await);
        let mut messages = zbus::MessageStream::from(&reader);
        let barrier = Barrier::start(reader.clone()).expect("a barrier thread");
        // The signal goes first; the barrier is sent after it was received by the bus.
        let to = reader.unique_name().expect("named").to_string();
        sender.emit_signal(Some(to.as_str()), "/org/a11y/atspi/accessible/7", WINDOW_EVENTS, "Create", &()).await.expect("sent");
        sender.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus.Peer"), "Ping", &()).await.expect("pinged");
        let serial = barrier.ping().expect("queued");
        let mut kinds = Vec::new();
        while let Some(message) = futures_util::StreamExt::next(&mut messages).await {
            let message = message.expect("a message");
            let header = message.header();
            if header.reply_serial() == Some(serial) {
                assert_eq!(header.sender().map(|s| s.as_str()), Some(crate::signals::BUS), "the bus stamps its own name on its return");
                kinds.push("return");
                break;
            }
            if message.message_type() == zbus::message::Type::Signal && header.member().map(|m| m.as_str()) == Some("Create") {
                kinds.push("create");
            }
        }
        kinds
    });
    let _ = daemon.kill();
    assert_eq!(kinds, ["create", "return"], "the signal sent before, then the return, on the one iterator");
}
