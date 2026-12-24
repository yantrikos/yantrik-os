//! Round 2 (#1828): no mail is lost between the judge and the person. **A mail that was judged to matter has
//! either been shown, or is counted on something the person can open.** Each test is one of the review's probes.

use super::*;
use yantrik_brain::judge::Judged;

/// What a courier does when the service says stored: every card told is posted, and said so.
fn post_all(mem: &Memory, c: &Connection, told: &[Told]) {
    for t in told {
        delivered_for(mem, c, t.id(), Delivery::Stored);
    }
}

fn card_ids(told: &[Told]) -> Vec<String> {
    told.iter().filter_map(|t| if let Told::Card { id, .. } = t { Some(id.clone()) } else { None }).collect()
}

fn summaries(told: &[Told]) -> Vec<(String, String, String)> {
    told.iter().filter_map(|t| if let Told::More { title, body, id, .. } = t { Some((id.clone(), title.clone(), body.clone())) } else { None }).collect()
}

fn thread(c: &Connection, g: &str) -> String {
    card_key(&entry(c, g).source_id)
}

const DAY: f64 = 86_400.0;

// ---- blocker 1: each piece of news is its own card, in the old one's place ------------------------------

#[test]
fn a_second_mail_in_a_thread_shows_in_a_card_of_its_own_in_the_old_ones_place() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let first = round(&mem, &c, &p, noon());
    let t = thread(&c, "g1");
    assert_eq!(card_ids(&first), vec![format!("mail:{t}-1")]);
    // The same day, the person pressed "Open Email" on it: the entry is closed.
    assert!(pressed(&c, &t, Pressed::Opened, noon() + 10.0));
    assert_eq!(entry(&c, "g1").state, State::Done);
    put(&c, vec![sig("b", "g1", Sender::Known)]);
    let second = round(&mem, &c, &p, noon() + 60.0);
    let Some(Told::Card { id, supersedes, n, title, .. }) = second.first() else { panic!("a second mail of a thread must show: {second:?}") };
    assert_eq!((id.as_str(), supersedes.as_deref(), *n), (format!("mail:{t}-2").as_str(), Some(format!("mail:{t}-1").as_str()), 2));
    assert_eq!(title, "Someone you write to asks you something", "and it says the newest");
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
}

#[test]
fn news_shows_the_next_day_also_when_the_card_was_dismissed_in_the_panel() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    round(&mem, &c, &p, noon());
    let t = thread(&c, "g1");
    // The person swept the card away in the panel: nothing is written to the entry, and the notice id is spent.
    put(&c, vec![sig("b", "g1", Sender::Known)]);
    let next_day = noon() + DAY;
    let told = round(&mem, &c, &p, next_day);
    assert_eq!(card_ids(&told), vec![format!("mail:{t}-2")], "{told:?}");
    put(&c, vec![sig("c", "g1", Sender::Known)]);
    let later = round(&mem, &c, &p, next_day + DAY);
    assert_eq!(card_ids(&later), vec![format!("mail:{t}-3")], "{later:?}");
}

/// "Not now" is the person's word for the thread: while they have it put away the thread's new mail waits
/// (the agenda's own rule, #1933), unjudged, and it is shown when the hold is over. It is not lost.
#[test]
fn news_after_not_now_waits_out_the_hold_and_then_shows() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    round(&mem, &c, &p, noon());
    let t = thread(&c, "g1");
    assert!(pressed(&c, &t, Pressed::NotNow, noon() + 10.0));
    put(&c, vec![sig("b", "g1", Sender::Known)]);
    assert!(card_ids(&round(&mem, &c, &p, noon() + DAY)).is_empty(), "put away for three days");
    let told = round(&mem, &c, &p, noon() + 10.0 + DISMISS_HOLD_SECS + 60.0);
    assert_eq!(card_ids(&told), vec![format!("mail:{t}-2")], "{told:?}");
}

#[test]
fn news_counts_against_the_days_limit_and_over_it_goes_into_the_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..CAP_OTHER).map(|i| sig(&format!("s{i}"), &format!("gs{i}"), Sender::Stranger)).collect());
    let told = round(&mem, &c, &p, noon());
    assert_eq!(card_ids(&told).len(), CAP_OTHER as usize);
    // A fourth mail of a thread that already has a card is a fourth card from a stranger: over the limit.
    put(&c, vec![sig("s0b", "gs0", Sender::Stranger)]);
    let told = round(&mem, &c, &p, noon() + 60.0);
    assert!(card_ids(&told).is_empty(), "{told:?}");
    let s = summaries(&told);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].1, "1 more mail");
}

// ---- blocker 2: the summary does not send the person to a list that is not there --------------------------

#[test]
fn the_summary_says_open_email_and_never_that_they_are_in_for_you() {
    let c = db();
    let (mem, mut p) = (Memory::new(), Fake::new());
    p.model = false;
    put(&c, vec![sig("m", "g1", Sender::Known)]);
    // Could not be judged (plain), over the limit, and let go: all three words appear in one card.
    let q = Fake::new().says(r#"{"asks":"nothing","sure":1}"#);
    put(&c, vec![sig("n", "gn", Sender::Stranger)]);
    let mut all = round(&mem, &c, &q, noon());
    all.extend(round(&mem, &c, &p, noon() + 60.0));
    for (_, title, body) in summaries(&all) {
        assert!(!body.contains("For you") && !title.contains("For you"), "{title} / {body}");
    }
    let (_, title, body) = summaries(&all).pop().expect("a summary");
    assert!(body.contains("Open Email to see them."), "{title} / {body}");
}

#[test]
fn what_is_over_the_limit_plain_or_not_judged_is_in_the_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    // 8 known cards, 2 over; and one the model could not make sense of (plain).
    put(&c, (0..(CAP_KNOWN + 2)).map(|i| sig(&format!("m{i}"), &format!("g{i}"), Sender::Known)).collect());
    p.script("m0", vec![]);
    let told = round(&mem, &c, &p, noon());
    assert_eq!(card_ids(&told).len(), CAP_KNOWN as usize);
    let s = summaries(&told);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].1, "2 more mails");
}

// ---- blocker 3: written down before it is posted, and marked posted after ---------------------------------

#[test]
fn a_card_is_handed_out_again_until_it_is_posted_also_after_a_restart() {
    let c = db();
    let p = Fake::new();
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let first = Memory::new();
    let mut told = turn(&first, &c, noon());
    pass(&first, &p);
    told.extend(turn(&first, &c, noon()));
    assert_eq!(told.len(), 1, "{told:?}");
    let id = told[0].id().to_string();
    // The courier is full, or the service is down: nothing was posted, and nothing said so.
    assert!(turn(&first, &c, noon() + 1.0).is_empty(), "not again while it is on its way");
    let again = turn(&first, &c, noon() + RESEND_SECS + 1.0);
    assert_eq!(again.iter().map(Told::id).collect::<Vec<_>>(), vec![id.as_str()], "handed out again, the same card");
    // The result was dropped before the post and the shell restarted: a new memory, the same file.
    let second = Memory::new();
    let after = turn(&second, &c, noon() + RESEND_SECS + 2.0);
    assert_eq!(after.iter().map(Told::id).collect::<Vec<_>>(), vec![id.as_str()]);
    assert_eq!(p.reads(), 1, "and the mail was not read again for it");
    // Posted: it is handed out no more.
    post_all(&second, &c, &after);
    assert!(turn(&second, &c, noon() + 10.0 * DAY / 24.0).is_empty());
    assert!(turn(&Memory::new(), &c, noon() + 20.0 * DAY / 24.0).is_empty());
}

#[test]
fn three_failed_posts_lose_nothing() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    let mut seen: Vec<String> = Vec::new();
    let mut at = noon();
    let mut told = turn(&mem, &c, at);
    pass(&mem, &p);
    told.extend(turn(&mem, &c, at));
    for _ in 0..3 {
        seen.extend(told.iter().map(|t| t.id().to_string()));
        at += RESEND_SECS + 1.0;
        told = turn(&mem, &c, at); // nobody said stored
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 2, "the same two cards each time: {seen:?}");
    assert_eq!(told.len(), 2, "still waiting to be posted after three failed posts");
    post_all(&mem, &c, &told);
    assert!(turn(&mem, &c, at + RESEND_SECS * 2.0).is_empty());
}

#[test]
fn an_older_card_not_yet_posted_is_never_posted_after_the_news_that_replaces_it() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let first = round_unposted(&mem, &c, &p, noon());
    assert_eq!(first.len(), 1);
    put(&c, vec![sig("b", "g1", Sender::Known)]);
    round_unposted(&mem, &c, &p, noon() + RESEND_SECS + 5.0);
    let t = thread(&c, "g1");
    // Whatever the courier does now, the card of the old news is never posted again: one card, the newest.
    let after = turn(&mem, &c, noon() + 3.0 * RESEND_SECS);
    assert_eq!(card_ids(&after), vec![format!("mail:{t}-2")], "one card for one piece of news: {after:?}");
    let Told::Card { supersedes, .. } = &after[0] else { panic!() };
    assert_eq!(supersedes.as_deref(), Some(format!("mail:{t}-1").as_str()), "in the old one's place, which the service finds or not");
}

/// A round that does not post anything.
fn round_unposted(mem: &Memory, c: &Connection, p: &Fake, now: f64) -> Vec<Told> {
    let mut told = turn(mem, c, now);
    pass(mem, p);
    told.extend(turn(mem, c, now));
    told
}

#[test]
fn a_card_the_service_will_never_take_is_counted_in_the_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let told = round_unposted(&mem, &c, &p, noon());
    delivered_for(&mem, &c, told[0].id(), Delivery::Refused);
    let after = turn(&mem, &c, noon() + 1.0);
    let s = summaries(&after);
    assert_eq!(s.len(), 1, "{after:?}");
    assert_eq!(s[0].1, "1 more mail", "the mail is counted on something the person can open");
    assert!(card_ids(&after).is_empty(), "and the card is not offered again");
    assert!(card_ids(&turn(&mem, &c, noon() + RESEND_SECS * 3.0)).is_empty());
}

#[test]
fn the_summary_is_handed_out_until_posted_and_one_version_stands() {
    let c = db();
    let (mem, mut p) = (Memory::new(), Fake::new());
    p.model = false;
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let told = round_unposted(&mem, &c, &p, noon());
    assert_eq!(summaries(&told).len(), 1);
    // The service was down. More comes: the one summary, current words, no second card for the old words.
    put(&c, vec![sig("b", "g2", Sender::Known)]);
    let later = round_unposted(&mem, &c, &p, noon() + RESEND_SECS + 1.0);
    let s = summaries(&later);
    assert_eq!(s.len(), 1, "{later:?}");
    post_all(&mem, &c, &later);
    assert!(turn(&mem, &c, noon() + 5.0 * RESEND_SECS).is_empty());
}

// ---- the clock goes back ------------------------------------------------------------------------------

#[test]
fn the_clock_set_back_a_day_makes_no_card_twice() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..4).map(|i| sig(&format!("s{i}"), &format!("gs{i}"), Sender::Stranger)).collect());
    let mut all = round(&mem, &c, &p, noon());
    put(&c, vec![sig("t0", "gs0", Sender::Stranger), sig("t1", "gt1", Sender::Stranger)]);
    all.extend(round(&mem, &c, &p, noon() - DAY));
    all.extend(round(&mem, &c, &p, noon() - DAY + 3600.0));
    let mut ids: Vec<&str> = all.iter().map(Told::id).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "no id was told twice, so no card is a duplicate: {ids:?}");
    // Nothing judged is lost: each of the six mails is in a card or counted in a summary.
    let carded = card_ids(&all).len() as i64;
    let counted: i64 = c.query_row("SELECT COALESCE(SUM(said_more), 0) FROM mail_more", [], |r| r.get(0)).unwrap();
    assert!(carded + counted >= 6, "{carded} + {counted}");
}

// ---- 500 waiting, one of them a friend ------------------------------------------------------------------

#[test]
fn a_friend_is_read_first_when_five_hundred_wait() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut all: Vec<Signal> = (0..500).map(|i| {
        let mut s = sig(&format!("s{i:03}"), &format!("gs{i:03}"), Sender::Stranger);
        s.at = noon() as i64 - 3000 + i as i64;
        s
    }).collect();
    let mut f = sig("friend", "gf", Sender::Known);
    f.at = noon() as i64 - 90_000;
    all.push(f);
    put(&c, all);
    let told = round(&mem, &c, &p, noon());
    assert_eq!(entry(&c, "gf").state, State::WaitingPerson, "the friend was judged in the first pass");
    assert!(told.iter().any(|t| matches!(t, Told::Card { interrupt: true, .. })));
    assert_eq!(p.reads(), PER_PASS, "ten in a pass");
}

#[test]
fn a_pass_ends_after_its_time_whatever_is_left() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..10).map(|i| sig(&format!("m{i}"), &format!("g{i}"), Sender::Known)).collect());
    turn(&mem, &c, noon());
    p.late_after.store(3, Ordering::SeqCst);
    pass(&mem, &p);
    assert_eq!(p.reads(), 3, "the pass ended after its time");
    p.late_after.store(usize::MAX, Ordering::SeqCst);
    pass(&mem, &p);
    assert_eq!(p.reads(), 3 + 7, "what was left is read at the next");
}

// ---- a short outage does not use up the mail --------------------------------------------------------------

#[test]
fn a_model_that_fails_leaves_the_mail_waiting_for_a_day_and_then_it_could_not_be_judged() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers((0..40).map(|_| Ans::Failed).collect());
    let came = noon() - 600.0;
    for k in 0..6 {
        round(&mem, &c, &p, noon() + k as f64 * 3600.0);
    }
    assert_eq!(entry(&c, "g1").state, State::WaitingModel, "six hours of a model that is down is not the end of the mail");
    assert!(p.questions() >= 6, "tried again each pass: {}", p.questions());
    // A day after it came, and the model still down: it could not be judged, and the person is told so.
    let told = round(&mem, &c, &p, came + 25.0 * 3600.0);
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some("No AI you allow for your mail read it."));
    assert_eq!(summaries(&told).len(), 1, "{told:?}");
}

#[test]
fn a_model_back_before_the_day_is_over_judges_the_mail() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers(vec![Ans::Failed, Ans::Failed, Ans::Failed]);
    for k in 0..3 {
        round(&mem, &c, &p, noon() + k as f64 * 600.0);
    }
    let told = round(&mem, &c, &p, noon() + 4.0 * 3600.0);
    assert_eq!(card_ids(&told).len(), 1, "{told:?}");
}

#[test]
fn no_model_at_home_leaves_the_mail_unjudged_and_says_so_once_a_day() {
    let c = db();
    let (mem, mut p) = (Memory::new(), Fake::new());
    p.model = false;
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Stranger)]);
    let told = round(&mem, &c, &p, noon());
    let s = summaries(&told);
    assert_eq!(s.len(), 1, "{told:?}");
    assert!(s[0].2.starts_with("2 new mails. No model at home may read them."), "{}", s[0].2);
    assert!(s[0].2.contains("Open Email to see them."));
    assert_eq!(entry(&c, "g1").state, State::WaitingModel, "unjudged, so that it is judged when a model is there");
    assert_eq!(p.reads(), 0, "nothing was read");
    // Again, later the same day: nothing new is said.
    assert!(round(&mem, &c, &p, noon() + 3600.0).is_empty());
    // The next day it is said again, once.
    let next = round(&mem, &c, &p, noon() + DAY);
    assert_eq!(summaries(&next).len(), 1, "{next:?}");
    // And when a model is there the mails are judged.
    let q = Fake::new();
    let later = round(&mem, &c, &q, noon() + DAY + 600.0);
    assert!(!card_ids(&later).is_empty(), "{later:?}");
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
}

// ---- one mail that panics ----------------------------------------------------------------------------------

#[test]
fn a_mail_that_panics_the_judge_is_counted_marked_unjudged_and_the_pass_goes_on() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("boom", "g2", Sender::Known), sig("c", "g3", Sender::Known)]);
    *p.panic_on.lock().unwrap() = Some("boom".into());
    let told = round(&mem, &c, &p, noon());
    assert_eq!(mem.panics(), 1, "counted");
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
    assert_eq!(entry(&c, "g3").state, State::WaitingPerson, "the pass went on");
    assert_eq!(store::reason_of(&c, entry(&c, "g2").id).as_deref(), Some("No AI you allow for your mail read it."), "marked as could not be judged");
    assert_eq!(card_ids(&told).len(), 2);
}

#[test]
fn the_panic_hook_keeps_the_message_of_a_guarded_read_out_of_stderr() {
    use std::panic;
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let before = panic::take_hook();
    panic::set_hook(Box::new(super::guard::hook(Box::new(move |info| {
        let msg = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        sink.lock().unwrap().push(msg);
    }))));
    let caught = super::guard::guarded(|| -> u8 { panic!("slice of {MARK} at byte 5") });
    let loose = panic::catch_unwind(|| panic!("outside {MARK2}"));
    panic::set_hook(before);
    assert!(caught.is_none());
    assert!(loose.is_err());
    let seen = seen.lock().unwrap().join("\n");
    assert!(!seen.contains(MARK), "the guarded message reached the hook underneath: {seen}");
    assert!(seen.contains(MARK2), "a panic outside the guard is reported as it was: {seen}");
}

const MARK2: &str = "OUTSIDE-THE-GUARD";

// ---- the switch goes off ------------------------------------------------------------------------------------

#[test]
fn clear_takes_the_judges_own_rows_with_it() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    round(&mem, &c, &p, noon());
    let rows = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(rows("mail_news") > 0);
    clear(&c);
    assert_eq!((rows("mail_news"), rows("mail_more")), (0, 0));
}

#[test]
fn a_press_on_a_card_finds_its_thread_by_the_cards_id() {
    let key = card_key("mail/acct/x");
    assert_eq!(thread_of(&format!("{key}-1")).as_deref(), Some(key.as_str()));
    assert_eq!(thread_of(&format!("{key}-42")).as_deref(), Some(key.as_str()));
    for bad in ["", "-1", &key, &format!("{key}-"), &format!("{key}-x"), "../etc-1", &format!("{key}0-1")] {
        assert_eq!(thread_of(bad), None, "{bad}");
    }
}

// ---- a crash between the outcome and the card ---------------------------------------------------------------

#[test]
fn a_crash_between_the_outcome_and_the_card_loses_nothing_and_a_crash_before_the_outcome_leaves_nothing() {
    let c = db();
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    let waiting = yantrik_brain::judge::waiting(&c, noon(), 10).unwrap();
    let day = cards::Day::open(&c, noon());
    let notice = |w: &yantrik_brain::judge::Waiting| match yantrik_brain::judge::decide(&w.facts, None, &Judged::Answer { asks: yantrik_brain::judge::Asks::Reply, sure: 1.0, amount: None, day: None, sign: None }) {
        yantrik_brain::judge::Outcome::Notice(n) => n,
        other => panic!("{other:?}"),
    };
    // The first: reserved and written, and the process ended before it was made real.
    let n0 = notice(&waiting[0]);
    day.reserve(&c, &waiting[0], &n0).expect("reserved");
    yantrik_brain::judge::apply(&c, &waiting[0], &yantrik_brain::judge::Outcome::Notice(n0), noon()).unwrap();
    // The second: reserved, and the process ended before the outcome was written.
    let n1 = notice(&waiting[1]);
    day.reserve(&c, &waiting[1], &n1).expect("reserved");
    drop(day);
    // After the restart.
    let told = turn(&Memory::new(), &c, noon() + 5.0);
    assert_eq!(card_ids(&told).len(), 1, "the mail that was judged to matter is told: {told:?}");
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
    assert_eq!(entry(&c, "g2").state, State::WaitingModel, "the other was never judged, so it is read again");
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM mail_news WHERE state = -1", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "nothing stays reserved");
}
