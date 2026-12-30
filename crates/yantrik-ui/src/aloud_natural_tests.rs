use crate::aloud_kokoro::Keeper;
use crate::aloud_kokoro_tests::{keeper, wait_for, world, World};
use crate::aloud_natural::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yantrik_aloud::{Sound, Voice};

/// Piper, as a stand-in: its sound is one byte, 9, at 22,050 Hz; it counts what it was asked and how it was ended.
#[derive(Default)]
struct FakePiper {
    made: AtomicUsize,
    stops: AtomicUsize,
    ended: AtomicUsize,
    /// The data of every sound that was played, in order.
    played: std::sync::Mutex<Vec<Vec<u8>>>,
}
impl Voice for FakePiper {
    fn make(&self, _: &str, _: &dyn Fn() -> bool) -> Result<Sound, String> {
        self.made.fetch_add(1, SeqCst);
        Ok(Sound { data: vec![9], rate: 22_050 })
    }
    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        if live() {
            self.played.lock().unwrap().push(sound.data.clone());
        }
    }
    fn stop(&self) {
        self.stops.fetch_add(1, SeqCst);
    }
}
impl Ending for FakePiper {
    fn end_all(&self, _: Duration) {
        self.ended.fetch_add(1, SeqCst);
    }
}

fn voice(w: &Arc<World>, wait_ms: u64) -> (NaturalVoice<FakePiper>, Arc<FakePiper>, Arc<Keeper>) {
    let piper = Arc::new(FakePiper::default());
    let k = keeper(w, 600_000, 1);
    (NaturalVoice::with_wait(piper.clone(), k.clone(), Duration::from_millis(wait_ms)), piper, k)
}

const ENGLISH: &str = "The answer is that you have a meeting at nine with the team.";
const GERMAN: &str = "Der Termin ist nicht um neun, er ist um zehn mit dem Team und der Chefin.";

fn natural(sound: &Sound) -> bool {
    sound.rate == 24_000
}
fn live() -> bool {
    true
}

#[test]
fn an_english_sentence_is_spoken_by_the_natural_voice_when_it_is_ready() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    let s = v.make(ENGLISH, &live).unwrap();
    assert!(natural(&s) && s.data == [1, 0, ENGLISH.len() as u8, 0]);
    assert_eq!(piper.made.load(SeqCst), 0);
}

#[test]
fn nothing_changes_where_the_files_the_memory_or_the_language_are_not_there() {
    for case in 0..3 {
        let w = world();
        match case {
            0 => w.files.store(false, SeqCst),
            1 => w.available.store(1 << 30, SeqCst),
            _ => {}
        }
        let (v, piper, k) = voice(&w, 100);
        k.prepare();
        let said = if case == 2 { GERMAN } else { ENGLISH };
        let s = v.make(said, &live).unwrap();
        assert_eq!(s.rate, 22_050, "case {case}");
        assert_eq!(piper.made.load(SeqCst), 1);
    }
}

#[test]
fn the_voice_is_chosen_once_per_answer_and_again_for_the_next() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
    // The same answer goes on: a German sentence in it, and memory that has run short, change nothing.
    w.available.store(1 << 30, SeqCst);
    assert!(natural(&v.make(GERMAN, &live).unwrap()));
    assert!(natural(&v.make("Done.", &live).unwrap()));
    assert_eq!(piper.made.load(SeqCst), 0);
    // The next answer (a stop comes first, as every new turn does): chosen again. The worker is there and is used, though what it holds
    // is no longer free; German is Piper's.
    v.stop();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()), "a ready worker is used with 1 GiB left");
    v.stop();
    w.available.store(8 << 30, SeqCst);
    assert_eq!(v.make(GERMAN, &live).unwrap().rate, 22_050, "German: Piper");
    v.stop();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
    assert_eq!(piper.made.load(SeqCst), 1);
}

#[test]
fn a_voice_that_is_not_ready_for_the_first_sentence_is_waited_for_a_moment_and_this_answer_goes_to_piper() {
    let w = world();
    w.start_takes.store(400, SeqCst);
    let (v, piper, k) = voice(&w, 60);
    k.prepare();
    let began = Instant::now();
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050);
    assert!(began.elapsed() < Duration::from_millis(300), "{:?}", began.elapsed());
    // The whole of this answer, though the worker is ready by now.
    wait_for("the worker", || k.ready());
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050);
    assert_eq!(piper.made.load(SeqCst), 2);
    v.stop();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()), "the next answer is the natural one's");
}

#[test]
fn a_sentence_that_fails_is_read_by_piper_with_the_rest_and_the_worker_rests_ten_minutes() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
    w.speak_error.store(true, SeqCst);
    let s = v.make(ENGLISH, &live).unwrap();
    assert_eq!(s.rate, 22_050, "that sentence is not lost");
    w.speak_error.store(false, SeqCst);
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050, "nor is the rest");
    assert_eq!(piper.made.load(SeqCst), 2);
    v.stop();
    k.prepare();
    assert_eq!(w.starts.load(SeqCst), 1, "not tried again at the next press");
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050, "and the next answer is Piper's too, for the wait");
}

#[test]
fn a_stop_while_a_sentence_is_made_throws_the_sound_away_and_the_worker_lives_on() {
    let w = world();
    w.speak_takes.store(80, SeqCst);
    let (v, _piper, k) = voice(&w, 200);
    k.prepare();
    let began = Instant::now();
    let stopped = || began.elapsed() < Duration::from_millis(30);
    assert!(v.make(ENGLISH, &stopped).is_err(), "the sound is thrown away when it comes");
    assert!(k.ready(), "the worker lives on");
    v.stop();
    w.speak_takes.store(0, SeqCst);
    assert!(natural(&v.make(ENGLISH, &live).unwrap()), "and speaks the next answer");
    assert_eq!(w.starts.load(SeqCst), 1);
}

#[test]
fn a_sentence_stopped_and_stuck_is_let_go_after_the_grace_so_the_next_answer_is_not_kept_waiting() {
    let w = world();
    w.speak_takes.store(30_000, SeqCst);
    let (v, _piper, k) = voice(&w, 200);
    k.prepare();
    let began = Instant::now();
    let stopped = || began.elapsed() < Duration::from_millis(30);
    assert!(v.make(ENGLISH, &stopped).is_err());
    let took = began.elapsed();
    assert!(took >= STOP_GRACE && took < STOP_GRACE + Duration::from_secs(2), "{took:?}");
}

#[test]
fn a_sound_with_nothing_in_it_is_no_sound_and_a_stopped_answer_is_not_made() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    assert!(v.make(ENGLISH, &|| false).is_err());
    assert_eq!(piper.made.load(SeqCst), 0);
    assert_eq!(k.facts(true).files, true);
}

#[test]
fn try_it_loads_the_worker_and_waits_for_it_beyond_the_first_wait() {
    let w = world();
    w.start_takes.store(250, SeqCst);
    let (v, piper, _k) = voice(&w, 20);
    v.trying();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
    assert_eq!(piper.made.load(SeqCst), 0);
}

#[test]
fn the_end_of_the_shell_ends_both_voices_and_both_workers() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    wait_for("the worker", || k.ready());
    v.end_all(Duration::from_secs(1));
    assert_eq!(piper.ended.load(SeqCst), 1);
    assert!(!k.ready());
    assert_eq!(w.dropped.load(SeqCst), 1);
}

#[test]
fn every_stop_reaches_piper_and_its_programs() {
    let w = world();
    let (v, piper, _k) = voice(&w, 200);
    v.stop();
    v.stop();
    assert_eq!(piper.stops.load(SeqCst), 2);
}

fn asked(w: &Arc<World>) -> Vec<(String, bool)> {
    w.asked.lock().unwrap().clone()
}

#[test]
fn try_it_begins_a_new_answer_so_it_is_said_by_the_voice_that_the_row_names() {
    let w = world();
    w.files.store(false, SeqCst);
    let (v, piper, k) = voice(&w, 200);
    // An answer that was chosen when the files were not there is Piper's, and goes on being so until a stop or a new answer.
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050);
    w.files.store(true, SeqCst);
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050, "the same answer");
    v.trying();
    let s = v.make("This is how I sound when I answer aloud.", &live).unwrap();
    assert!(natural(&s), "Settings said Heart and Try it spoke as Lessac");
    assert!(k.ready());
    assert_eq!(piper.made.load(SeqCst), 2);
}

#[test]
fn try_it_that_said_nothing_leaves_no_mark_for_the_next_real_answer() {
    // In Private mode the line is dropped by the queue's gate: nothing was made. The next real answer must not wait for the worker as
    // "Try it" does (up to 20 s), but only as long as any answer does.
    let w = world();
    w.start_takes.store(400, SeqCst);
    let (v, piper, _k) = voice(&w, 60);
    v.trying();
    v.stop(); // the next real answer begins, as every one does
    let began = Instant::now();
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050, "Piper's: the worker is not ready");
    assert!(began.elapsed() < Duration::from_millis(300), "{:?}", began.elapsed());
    assert_eq!(piper.made.load(SeqCst), 1);
}

#[test]
fn the_first_sentence_of_a_turn_and_its_rest_are_asked_as_the_first_and_no_other() {
    let w = world();
    let (v, _piper, k) = voice(&w, 200);
    k.prepare();
    v.make_first("Your calendar for today has three meetings,", &live).unwrap();
    v.make_first("the first one starts at nine.", &live).unwrap();
    v.make("Here is more.", &live).unwrap();
    v.stop();
    v.make_first("A new answer.", &live).unwrap();
    assert_eq!(
        asked(&w),
        [
            ("Your calendar for today has three meetings,".to_string(), true),
            ("the first one starts at nine.".to_string(), true),
            ("Here is more.".to_string(), false),
            ("A new answer.".to_string(), true)
        ]
    );
}

#[test]
fn it_asks_for_the_first_sentence_in_two_parts_only_while_its_worker_is_ready() {
    let w = world();
    let (v, _piper, k) = voice(&w, 200);
    assert!(!v.short_first(), "nothing loaded");
    k.prepare();
    wait_for("the worker", || k.ready());
    assert!(v.short_first());
    v.end_all(Duration::from_secs(1));
    assert!(!v.short_first(), "let go");
}

/// The queue of the shell with the natural voice and no gate but an open one: what is played, in order, as Piper's sound is one byte.
fn said_through_the_queue(w: &Arc<World>, lines: &[&str]) -> Vec<Vec<u8>> {
    struct Open;
    impl yantrik_aloud::Gate for Open {
        fn may_speak(&self) -> bool {
            true
        }
    }
    let (v, piper, k) = voice(w, 200);
    k.prepare();
    wait_for("the worker", || k.ready());
    let aloud = yantrik_aloud::Aloud::new(Arc::new(v), Arc::new(Open));
    for line in lines {
        assert!(aloud.line(line));
    }
    assert!(aloud.wait_until_still(Duration::from_secs(5)));
    wait_for("all played", || piper.played.lock().unwrap().len() >= lines.len());
    let said = piper.played.lock().unwrap().clone();
    said
}

const LONG: &str = "Your calendar for today has three meetings, the first one starts at nine and the last one ends at four.";
const HEAD: &str = "Your calendar for today has three meetings,";
const REST: &str = "the first one starts at nine and the last one ends at four.";

#[test]
fn a_long_first_sentence_is_said_in_two_parts_and_nothing_takes_the_worker_between_them() {
    let w = world();
    w.speak_takes.store(30, SeqCst);
    let said = said_through_the_queue(&w, &[LONG, "Then it is lunch."]);
    let sound = |text: &str| vec![1, 0, text.len() as u8, 0];
    assert_eq!(said, [sound(HEAD), sound(REST), sound("Then it is lunch.")], "the queue's own order, and the natural voice for all of it");
    assert_eq!(asked(&w), [(HEAD.to_string(), true), (REST.to_string(), true), ("Then it is lunch.".to_string(), false)]);
}

#[test]
fn what_comes_after_a_worker_that_died_is_never_lost_every_sentence_is_said_once() {
    let w = world();
    w.die_at.store(2, SeqCst); // the second thing asked: the rest of the first sentence
    let said = said_through_the_queue(&w, &[LONG, "Then it is lunch.", "And then home."]);
    let sound = |text: &str| vec![1, 0, text.len() as u8, 0];
    assert_eq!(said, [sound(HEAD), vec![9], vec![9], vec![9]], "the head by the worker; the rest and the two after it by Piper, each once");
}

#[test]
fn a_sentence_that_cannot_be_made_is_read_by_piper_and_the_rest_of_the_answer_goes_on_with_the_natural_voice() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
    w.speak_cannot.store(true, SeqCst);
    assert_eq!(v.make("Sentence two.", &live).unwrap().rate, 22_050, "that sentence is not lost");
    w.speak_cannot.store(false, SeqCst);
    assert!(natural(&v.make("Sentence three.", &live).unwrap()), "the rest of the answer is the worker's");
    assert_eq!(piper.made.load(SeqCst), 1);
    assert!(k.ready() && k.eligible(), "the worker is well, and not rested ten minutes");
}


#[test]
fn a_machine_found_too_slow_goes_on_with_this_answer_and_gives_the_next_one_to_piper() {
    let w = world();
    w.sentence_sound_ms.store(2000, SeqCst);
    w.speak_takes.store(23, SeqCst);
    let piper = Arc::new(FakePiper::default());
    let k = crate::aloud_kokoro_tests::keeper_measuring(&w);
    let v = NaturalVoice::with_wait(piper.clone(), k.clone(), Duration::from_millis(200));
    k.prepare();
    wait_for("the worker", || k.ready());
    for _ in 0..4 {
        assert!(natural(&v.make(ENGLISH, &live).unwrap()), "the answer keeps its voice, though the third sentence found the machine slow");
    }
    assert!(k.too_slow());
    v.stop();
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050, "the next answer is Lessac's");
    assert_eq!(piper.made.load(SeqCst), 1);
}
