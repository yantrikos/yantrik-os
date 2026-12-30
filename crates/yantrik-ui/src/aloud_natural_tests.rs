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
fn the_first_sentence_of_an_answer_is_asked_as_the_first_and_no_other() {
    let w = world();
    let (v, _piper, k) = voice(&w, 200);
    k.prepare();
    v.make("Done.", &live).unwrap();
    v.make("Here is more.", &live).unwrap();
    v.make("And the last.", &live).unwrap();
    v.stop();
    v.make("A new answer.", &live).unwrap();
    assert_eq!(
        asked(&w),
        [("Done.".to_string(), true), ("Here is more.".to_string(), false), ("And the last.".to_string(), false), ("A new answer.".to_string(), true)]
    );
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

const FIRST: &str = "Your calendar for today has three meetings, the first one starts at nine and the last one ends at four.";
const HEAD: &str = "Your calendar for today has three meetings,";
const TAIL: &str = "the first one starts at nine and the last one ends at four.";

#[test]
fn a_long_first_sentence_is_made_in_two_parts_the_first_is_heard_while_the_second_is_made() {
    let w = world();
    w.speak_takes.store(40, SeqCst);
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    let began = Instant::now();
    let s = v.make(FIRST, &live).unwrap();
    assert!(began.elapsed() < Duration::from_millis(75), "only the first part was made: {:?}", began.elapsed());
    assert_eq!(s.data, [1, 0, HEAD.len() as u8, 0]);
    assert_eq!(asked(&w), [(HEAD.to_string(), true)]);
    v.play(&s, &live);
    assert_eq!(asked(&w), [(HEAD.to_string(), true), (TAIL.to_string(), false)]);
    assert_eq!(*piper.played.lock().unwrap(), [vec![1, 0, HEAD.len() as u8, 0], vec![1, 0, TAIL.len() as u8, 0]], "the first, then the second");
    assert_eq!(piper.made.load(SeqCst), 0);
}

#[test]
fn only_the_first_sentence_is_cut_a_short_one_is_not_and_a_piper_answer_never() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    let first = v.make("Done.", &live).unwrap();
    v.play(&first, &live);
    let second = v.make(FIRST, &live).unwrap();
    v.play(&second, &live);
    assert_eq!(asked(&w), [("Done.".to_string(), true), (FIRST.to_string(), false)]);
    assert_eq!(piper.played.lock().unwrap().len(), 2);
    // Piper's answer: whole.
    let w = world();
    w.files.store(false, SeqCst);
    let (v, piper, _k) = voice(&w, 200);
    let s = v.make(FIRST, &live).unwrap();
    v.play(&s, &live);
    assert_eq!((piper.made.load(SeqCst), piper.played.lock().unwrap().len()), (1, 1));
}

#[test]
fn the_second_part_that_cannot_be_made_is_read_by_piper_and_a_stop_leaves_it_unsaid() {
    let w = world();
    let (v, piper, k) = voice(&w, 200);
    k.prepare();
    let s = v.make(FIRST, &live).unwrap();
    w.speak_cannot.store(true, SeqCst);
    v.play(&s, &live);
    assert_eq!(piper.made.load(SeqCst), 1, "the second part: Piper");
    assert_eq!(piper.played.lock().unwrap().len(), 2, "both are heard");
    // A stop before the first part is over: the second is not played.
    w.speak_cannot.store(false, SeqCst);
    v.stop();
    let s = v.make(FIRST, &live).unwrap();
    // The stop comes while the first part plays: the first call of `live` (the player's) says yes, every later one no.
    let calls = AtomicUsize::new(0);
    let before = piper.played.lock().unwrap().len();
    v.play(&s, &|| calls.fetch_add(1, SeqCst) == 0);
    assert_eq!(piper.played.lock().unwrap().len(), before + 1, "the first part only");
}

#[test]
fn a_second_part_that_waits_for_the_worker_does_not_send_the_next_sentence_to_piper() {
    let w = world();
    w.speak_takes.store(120, SeqCst);
    let (v, piper, k) = voice(&w, 50);
    k.prepare();
    let v = Arc::new(v);
    let s = v.make(FIRST, &live).unwrap();
    let player = {
        let v = v.clone();
        std::thread::spawn(move || v.play(&s, &live))
    };
    std::thread::sleep(Duration::from_millis(30)); // the second part is out; the next sentence is made meanwhile
    let next = v.make("Then it is lunch.", &live).unwrap();
    player.join().unwrap();
    assert!(natural(&next), "it waited for the worker and was not sent to Piper");
    assert_eq!(piper.made.load(SeqCst), 0);
}
