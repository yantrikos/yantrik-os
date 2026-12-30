use super::pcm::{LEAD, PAUSE, TAIL};
use super::speak::*;
use super::style::{Style, DIM};
use super::wire::MAX_SOUND;

/// Every letter is one sign `a` (number 43), every other sign stays: a word of n letters is n signs.
struct Letters;
impl Phonemizer for Letters {
    fn phonemes(&self, text: &str) -> Result<String, Failed> {
        Ok(text.chars().map(|c| if c.is_alphabetic() { 'a' } else { c }).collect())
    }
}

/// Gives back the signs it was asked for, one sample of 0.5 each, with a second of silence at both ends; and keeps what it was asked.
#[derive(Default)]
struct Echo {
    asked: Vec<(Vec<i64>, f32)>,
}
impl Model for Echo {
    fn run(&mut self, ids: &[i64], style: &[f32; DIM]) -> Result<Vec<f32>, Failed> {
        self.asked.push((ids.to_vec(), style[0]));
        let mut s = vec![0.0; 24_000];
        s.extend(vec![0.5; ids.len() - 2]);
        s.extend(vec![0.0; 24_000]);
        Ok(s)
    }
}

fn style() -> Style {
    let bytes: Vec<u8> = (0..510 * DIM).flat_map(|i| ((i / DIM) as f32).to_le_bytes()).collect();
    Style::parse(&bytes).unwrap()
}

fn samples(pcm: &[u8]) -> Vec<i16> {
    pcm.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
}

#[test]
fn a_short_sentence_is_padded_styled_by_its_length_and_trimmed() {
    let mut model = Echo::default();
    let pcm = speak("Hello", &Letters, &style(), &mut model).unwrap();
    assert_eq!(model.asked.len(), 1);
    let (ids, row) = &model.asked[0];
    assert_eq!(ids, &[0, 43, 43, 43, 43, 43, 0], "the padding is number 0 at both ends");
    assert_eq!(*row, 4.0, "the row is the number of signs, without the padding, less one");
    let s = samples(&pcm);
    assert_eq!(s.len(), LEAD + 5 + TAIL, "a second of silence at each end is cut to what may stay");
    assert_eq!(s[LEAD], 16383);
}

#[test]
fn a_sentence_over_510_signs_is_cut_and_every_word_is_said_with_a_pause_between_the_pieces() {
    let text = (0..100).map(|n| format!("word{}", "x".repeat(n % 3))).collect::<Vec<_>>().join(", ");
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let mut model = Echo::default();
    let pcm = speak(&text, &Letters, &style(), &mut model).unwrap();
    assert!(model.asked.len() >= 2, "{}", model.asked.len());
    let mut said = 0;
    for (ids, _) in &model.asked {
        assert!(ids.len() - 2 <= 510, "{}", ids.len());
        assert_eq!((ids[0], ids[ids.len() - 1]), (0, 0));
        said += ids.iter().filter(|n| **n == 43).count();
    }
    assert_eq!(said, letters, "no letter is dropped");
    // The model gives back one 0.5 sample per sign (letters, commas and spaces, padding off). Each piece is trimmed to LEAD + signs + TAIL
    // and the pieces are joined with the pause: the pause is the only silence added.
    let signs: usize = model.asked.iter().map(|(ids, _)| ids.len() - 2).sum();
    let n = model.asked.len();
    assert_eq!(samples(&pcm).len(), signs + n * (LEAD + TAIL) + (n - 1) * PAUSE);
}

/// The phonemizer gives Kokoro's phonemes already (`Espeak` changes the IPA once): the worker does not change them again.
#[test]
fn the_phonemes_are_not_changed_a_second_time() {
    struct Ready;
    impl Phonemizer for Ready {
        fn phonemes(&self, _: &str) -> Result<String, Failed> {
            Ok("xr".into()) // `x` and `r` are signs of the table, and also what the changes of the IPA would turn into `k` and `ɹ`
        }
    }
    let mut model = Echo::default();
    speak("Hi", &Ready, &style(), &mut model).unwrap();
    assert_eq!(model.asked[0].0, [0, 66, 60, 0]);
}

#[test]
fn a_word_the_model_cannot_take_whole_is_refused() {
    let mut model = Echo::default();
    assert_eq!(speak(&"x".repeat(600), &Letters, &style(), &mut model), Err(Failed::TooLong));
    assert!(model.asked.is_empty());
}

#[test]
fn a_text_with_nothing_to_say_is_no_sound_and_the_model_is_not_asked() {
    struct Nothing;
    impl Phonemizer for Nothing {
        fn phonemes(&self, _: &str) -> Result<String, Failed> {
            Ok(String::new())
        }
    }
    let mut model = Echo::default();
    assert_eq!(speak("...", &Nothing, &style(), &mut model), Ok(Vec::new()));
    assert!(model.asked.is_empty());
}

#[test]
fn a_failure_of_a_step_is_named_and_nothing_partial_comes_out() {
    struct Broken;
    impl Phonemizer for Broken {
        fn phonemes(&self, _: &str) -> Result<String, Failed> {
            Err(Failed::Phonemes)
        }
    }
    struct Dies;
    impl Model for Dies {
        fn run(&mut self, _: &[i64], _: &[f32; DIM]) -> Result<Vec<f32>, Failed> {
            Err(Failed::Model)
        }
    }
    assert_eq!(speak("Hi", &Broken, &style(), &mut Echo::default()), Err(Failed::Phonemes));
    assert_eq!(speak("Hi", &Letters, &style(), &mut Dies), Err(Failed::Model));
}

#[test]
fn more_sound_than_may_be_sent_is_refused() {
    struct Long;
    impl Model for Long {
        fn run(&mut self, _: &[i64], _: &[f32; DIM]) -> Result<Vec<f32>, Failed> {
            Ok(vec![0.5; MAX_SOUND / 2 + 1])
        }
    }
    assert_eq!(speak("Hi", &Letters, &style(), &mut Long), Err(Failed::TooMuch));
}
