//! What should show, on the new shape: the probes of both reviews, each answered by `wanted`, a pure read of the
//! agenda. A real in-memory database, a fake clock, fake ports.

use super::*;

pub(super) const DAY: f64 = 86_400.0;

fn at(mut s: Signal, when: f64) -> Signal {
    s.at = when as i64;
    s
}

fn say(p: &Fake, a: &str) {
    *p.default_answer.lock().unwrap() = a.into();
}

fn now_wanted(c: &Connection, now: f64) -> Wanted {
    want(c, now, RUN)
}

#[test]
fn a_second_mail_in_a_thread_is_one_card_that_says_the_newest_and_that_there_is_one_more() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![at(sig("a", "g1", Sender::Known), noon() - 600.0)]);
    let first = round(&mem, &c, &p, noon());
    say(&p, r#"{"asks":"meet","sure":1}"#);
    put(&c, vec![at(sig("b", "g1", Sender::Known), noon() - 300.0)]);
    let second = round(&mem, &c, &p, noon() + 1.0);
    assert_eq!(second.cards.len(), 1, "one card to a thread: {second:?}");
    let k = &second.cards[0];
    assert_eq!(k.title, "Someone you write to wants to meet", "the newest by arrival");
    assert!(k.why.ends_with("And 1 more mail in this thread."), "{}", k.why);
    assert_ne!(k.rev, first.cards[0].rev, "news is another rev, and takes the old one's place");
    assert_eq!(k.thread, first.cards[0].thread);
}

#[test]
fn news_after_the_card_was_pressed_shows_the_same_day_and_the_next_day() {
    for later in [3600.0, DAY] {
        let c = db();
        let (mem, p) = (Memory::new(), Fake::new());
        put(&c, vec![at(sig("a", "g1", Sender::Known), noon() - 600.0)]);
        round(&mem, &c, &p, noon());
        assert!(pressed(&c, &thread(&c, "g1"), Pressed::Opened, noon() + 5.0));
        assert!(now_wanted(&c, noon() + 6.0).cards.is_empty(), "dealt with");
        say(&p, r#"{"asks":"reply","sure":1}"#);
        put(&c, vec![at(sig("b", "g1", Sender::Known), noon() + later - 600.0)]);
        let w = round(&mem, &c, &p, noon() + later);
        assert_eq!(w.cards.len(), 1, "later {later}: {w:?}");
        assert!(!w.cards[0].why.contains("And 1 more"), "only the new one is undealt: {}", w.cards[0].why);
    }
}

#[test]
fn news_after_not_now_waits_out_the_hold_is_counted_meanwhile_and_then_shows() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![at(sig("a", "g1", Sender::Known), noon() - 600.0)]);
    round(&mem, &c, &p, noon());
    assert!(pressed(&c, &thread(&c, "g1"), Pressed::NotNow, noon() + 5.0));
    put(&c, vec![at(sig("b", "g1", Sender::Known), noon() + 100.0)]);
    let during = round(&mem, &c, &p, noon() + 3600.0);
    assert!(during.cards.is_empty(), "{during:?}");
    assert_eq!(summary(&during).0, "1 new mail in threads you put away", "{during:?}");
    assert!(!summary(&during).1.contains("For you"));
    let after = round(&mem, &c, &p, noon() + 5.0 + DISMISS_HOLD_SECS + 10.0);
    assert_eq!(after.cards.len(), 1, "{after:?}");
    assert!(after.more.is_none(), "{after:?}");
}

#[test]
fn a_thread_waved_away_in_for_you_is_not_wanted_until_news_comes() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![at(sig("a", "g1", Sender::Known), noon() - 600.0)]);
    round(&mem, &c, &p, noon());
    store::dismiss(&c, entry(&c, "g1").id, 3.0 * DAY, noon() + 1.0).unwrap();
    assert!(now_wanted(&c, noon() + 2.0).cards.is_empty());
    assert!(now_wanted(&c, noon() + 10.0 * DAY).cards.is_empty(), "still dealt with when the hold is over");
}

#[test]
fn eight_cards_a_day_from_people_the_person_writes_to_three_from_the_rest_and_the_rest_in_one_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut all: Vec<Signal> = (0..10).map(|i| at(sig(&format!("k{i}"), &format!("gk{i}"), Sender::Known), noon() - 1000.0 + i as f64)).collect();
    all.extend((0..5).map(|i| at(sig(&format!("s{i}"), &format!("gs{i}"), Sender::Stranger), noon() - 500.0 + i as f64)));
    put(&c, all);
    for k in 0..4 {
        round(&mem, &c, &p, noon() + k as f64);
    }
    let w = now_wanted(&c, noon() + 10.0);
    assert_eq!(w.cards.iter().filter(|k| k.interrupt || k.title.starts_with("Someone you")).count(), CAP_KNOWN, "{w:?}");
    assert_eq!(w.cards.len(), CAP_KNOWN + CAP_OTHER, "{w:?}");
    assert_eq!(summary(&w).0, "4 more mails", "2 known and 2 others over the limit: {w:?}");
    assert!(summary(&w).1.contains("Open Email to see them."));
    assert!(!summary(&w).1.contains("For you"));
    // In order of arrival: the first eight of the known are the cards, the last two are over.
    for i in 0..8 {
        assert!(w.cards.iter().any(|k| k.thread == thread(&c, &format!("gk{i}"))), "gk{i}");
    }
}

#[test]
fn a_flood_of_two_hundred_strangers_is_three_cards_and_one_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let all: Vec<Signal> = (0..200).map(|i| at(sig(&format!("s{i:03}"), &format!("gs{i:03}"), Sender::Stranger), noon() - 5000.0 + i as f64)).collect();
    put(&c, all);
    for k in 0..25 {
        round(&mem, &c, &p, noon() + k as f64);
    }
    let w = now_wanted(&c, noon() + 100.0);
    assert_eq!(w.cards.len(), 3, "{w:?}");
    assert_eq!(summary(&w).0, "197 more mails");
    assert!(w.cards.iter().all(|k| !k.interrupt), "a stranger never interrupts");
}

#[test]
fn dealing_with_a_card_does_not_let_the_next_one_in() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..4).map(|i| at(sig(&format!("s{i}"), &format!("g{i}"), Sender::Stranger), noon() - 500.0 + i as f64)).collect());
    let w = round(&mem, &c, &p, noon());
    assert_eq!((w.cards.len(), summary(&w).0), (3, "1 more mail"));
    assert!(pressed(&c, &w.cards[0].thread, Pressed::Opened, noon() + 1.0));
    let after = now_wanted(&c, noon() + 2.0);
    assert_eq!((after.cards.len(), summary(&after).0), (2, "1 more mail"), "the day's limit is the day's, not the panel's: {after:?}");
}

#[test]
fn the_limits_follow_the_day_the_mail_came_across_midnight_and_a_restart() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut all: Vec<Signal> = (0..4).map(|i| at(sig(&format!("a{i}"), &format!("ga{i}"), Sender::Stranger), noon() - 600.0 + i as f64)).collect();
    all.extend((0..4).map(|i| at(sig(&format!("b{i}"), &format!("gb{i}"), Sender::Stranger), noon() + DAY - 600.0 + i as f64)));
    put(&c, all);
    for k in 0..4 {
        round(&mem, &c, &p, noon() + DAY + k as f64);
    }
    let w = now_wanted(&c, noon() + DAY + 100.0);
    assert_eq!(w.cards.len(), 6, "3 for each day: {w:?}");
    assert_eq!(summary(&w).0, "2 more mails");
    // Midnight, a restart (a new memory), and a clock set back change nothing that is wanted.
    let again = round(&Memory::new(), &c, &p, noon() + DAY + 200.0);
    assert_eq!(again.cards, w.cards);
    assert_eq!(now_wanted(&c, noon() + 2.0 * DAY).cards, w.cards, "the next day");
    assert_eq!(now_wanted(&c, noon() - DAY).cards, w.cards, "the clock set back a day");
}

#[test]
fn a_friend_is_not_kept_waiting_behind_strangers_and_never_by_their_cap() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut all: Vec<Signal> = (0..30).map(|i| at(sig(&format!("s{i:02}"), &format!("gs{i:02}"), Sender::Stranger), noon() - 1000.0 + i as f64)).collect();
    all.push(at(sig("f", "gf", Sender::Known), noon() - 900.0));
    put(&c, all);
    let w = round(&mem, &c, &p, noon());
    assert!(w.cards.iter().any(|k| k.thread == thread(&c, "gf") && k.interrupt), "{w:?}");
}

#[test]
fn what_is_wanted_is_the_same_each_time_it_is_asked_and_a_rev_is_what_the_card_says() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![at(sig("a", "g1", Sender::Known), noon() - 600.0)]);
    let w = round(&mem, &c, &p, noon());
    assert_eq!(now_wanted(&c, noon()), w);
    assert_eq!(want(&c, noon(), RUN), want(&c, noon(), RUN));
    let other = want(&c, noon(), RUN + 1);
    assert_ne!(other.cards[0].rev, w.cards[0].rev, "the switch's generation is in the rev");
    assert_eq!(other.cards[0].title, w.cards[0].title);
    assert!(w.cards[0].rev.len() == 12 && w.cards[0].id().starts_with(&format!("mail:{}-", w.cards[0].thread)));
    assert!(thread_of(w.cards[0].id().strip_prefix("mail:").unwrap()).is_some());
}

fn ids(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("id{i}")).collect()
}

fn ask() -> Ask<'static> {
    Ask { generation: RUN, no_model: false, swept: &[] }
}

#[test]
fn the_summary_never_says_for_you_and_says_what_is_in_it() {
    use super::super::wanted::{plan, Counts};
    for (c, title) in [
        (Counts { put_away: ids(2), silent: 0, unread: vec![] }, "2 new mails in threads you put away"),
        (Counts { put_away: vec![], silent: 0, unread: ids(3) }, "3 new mails not read"),
        (Counts { put_away: vec![], silent: 4, unread: vec![] }, "4 mails let go in silence today"),
    ] {
        let w = plan(&[], &c, &ask(), noon());
        let m = w.more.unwrap();
        assert_eq!(m.title, title);
        assert!(!m.body.contains("For you") && !m.title.contains("For you"), "{}", m.body);
    }
    let w = plan(&[], &Counts { put_away: vec![], silent: 0, unread: ids(3) }, &ask(), noon());
    assert_eq!(w.more.unwrap().body, "3 new mails. No model at home may read them. Open Email to see them.");
    assert!(plan(&[], &Counts::default(), &ask(), noon()).more.is_none());
}

#[test]
fn the_silent_count_alone_is_one_summary_a_day_and_does_not_bring_back_a_swept_one() {
    use super::super::wanted::{plan, Counts};
    let a = plan(&[], &Counts { silent: 1, ..Counts::default() }, &ask(), noon()).more.unwrap();
    let b = plan(&[], &Counts { silent: 2, ..Counts::default() }, &ask(), noon()).more.unwrap();
    let next = plan(&[], &Counts { silent: 2, ..Counts::default() }, &ask(), noon() + 86_400.0).more.unwrap();
    assert_eq!(a.rev, b.rev, "one more mail let go is not news");
    assert_ne!(a.rev, next.rev, "the next day is");
}

#[test]
fn no_model_at_home_is_counted_in_the_summary_and_the_mail_stays_unjudged() {
    let c = db();
    let (mem, mut p) = (Memory::new(), Fake::new());
    p.model = false;
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Stranger)]);
    let w = round(&mem, &c, &p, noon());
    assert_eq!(summary(&w), ("2 new mails not read", "2 new mails. No model at home may read them. Open Email to see them."), "{w:?}");
    assert_eq!(entry(&c, "g1").state, State::WaitingModel);
    assert_eq!(p.reads(), 0);
    // A model is there: the mails are judged and the summary goes.
    let q = Fake::new();
    let later = round(&mem, &c, &q, noon() + 600.0);
    assert_eq!(later.cards.len(), 2, "{later:?}");
    assert!(later.more.is_none());
}
