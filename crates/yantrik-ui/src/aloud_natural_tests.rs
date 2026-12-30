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
}
impl Voice for FakePiper {
    fn make(&self, _: &str, _: &dyn Fn() -> bool) -> Result<Sound, String> {
        self.made.fetch_add(1, SeqCst);
        Ok(Sound { data: vec![9], rate: 22_050 })
    }
    fn play(&self, _: &Sound, _: &dyn Fn() -> bool) {}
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
    // The next answer (a stop comes first, as every new turn does): chosen again.
    v.stop();
    assert_eq!(v.make(ENGLISH, &live).unwrap().rate, 22_050);
    v.stop();
    w.available.store(8 << 30, SeqCst);
    assert_eq!(v.make(GERMAN, &live).unwrap().rate, 22_050, "German: Piper");
    v.stop();
    assert!(natural(&v.make(ENGLISH, &live).unwrap()));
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
