//! The film (#1985): sixty seconds of stills at thirty a second, as one pure timeline. What happens at which picture is decided here,
//! so that it can be tested; `examples/become` draws it (`--film <folder> --records <file>`) and puts the words on.
//!
//! The river, the sentence typed, the light gathering, the trip coming in, the eye travelling once along it, a paper opened
//! (its lantern comes near), and home.

/// Pictures a second, seconds, pictures.
pub const FPS: u32 = 30;
pub const SECONDS: u32 = 60;
pub const FRAMES: usize = (FPS * SECONDS) as usize;

/// What is happening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    /// Today's river, as it is.
    River,
    /// The sentence is typed in the line at the bottom.
    Sentence,
    /// Enter: the light lets go and gathers, and the line says it is looking.
    Gathering,
    /// The answer is there: the light becomes the trip.
    Flight,
    /// The trip at rest, the eye at its start, with its names.
    Settled,
    /// The eye goes once along the way, from the first day to the last.
    Travel,
    /// The eye comes to a paper's lantern, which comes near, and the film says what was opened.
    Paper,
    /// The way back to today.
    Home,
    /// Today's river again.
    Rest,
}

/// A change of shape that begins at this picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    Gathering,
    Trip,
    Back,
}

/// Everything the one picture `frame` needs to be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub frame: usize,
    pub beat: Beat,
    pub begin: Option<Begin>,
    /// How many letters of the sentence are in the line.
    pub typed: usize,
    /// Where the eye is on the trip, 0 (the first day) to 1 (the last). 0 outside the trip.
    pub along: f32,
    /// The paper's lantern has been opened: its name is said.
    pub opened: bool,
    /// The names are on the picture: only when the light has settled on the trip.
    pub names: bool,
}

/// When each beat begins, in seconds.
const SENTENCE: f32 = 6.0;
const TYPING_FROM: f32 = 6.3;
const TYPING_SECONDS: f32 = 2.2;
const GATHERING: f32 = 9.0;
const FLIGHT: f32 = 11.2;
const SETTLED: f32 = 13.6;
const TRAVEL: f32 = 15.6;
const PAPER: f32 = 39.6;
const PAPER_COMES: f32 = 2.4;
const OPENED: f32 = 44.0;
const HOME: f32 = 48.0;
const REST: f32 = 50.4;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Picture number `frame` of the film, for a sentence of `letters` letters and a paper whose lantern is at `paper_at` (0 to 1 along
/// the trip). A picture after the last is the last.
pub fn shot(frame: usize, letters: usize, paper_at: f32) -> Shot {
    let t = frame as f32 / FPS as f32;
    let first = |at: f32| frame == (at * FPS as f32).round() as usize;
    let beat = match t {
        t if t < SENTENCE => Beat::River,
        t if t < GATHERING => Beat::Sentence,
        t if t < FLIGHT => Beat::Gathering,
        t if t < SETTLED => Beat::Flight,
        t if t < TRAVEL => Beat::Settled,
        t if t < PAPER => Beat::Travel,
        t if t < HOME => Beat::Paper,
        t if t < REST => Beat::Home,
        _ => Beat::Rest,
    };
    let begin = if first(GATHERING) {
        Some(Begin::Gathering)
    } else if first(FLIGHT) {
        Some(Begin::Trip)
    } else if first(HOME) {
        Some(Begin::Back)
    } else {
        None
    };
    // A letter at a time, at most one a picture.
    let typed = if beat == Beat::Sentence {
        let rate = (letters as f32 / TYPING_SECONDS).min(FPS as f32);
        (((t - TYPING_FROM).max(0.0) * rate).round() as usize).min(letters)
    } else {
        0
    };
    let paper_at = paper_at.clamp(0.0, 1.0);
    let along = match beat {
        Beat::Travel => ((t - TRAVEL) / (PAPER - TRAVEL - 1.0 / FPS as f32)).clamp(0.0, 1.0),
        Beat::Paper => 1.0 + (paper_at - 1.0) * smooth((t - PAPER) / PAPER_COMES),
        _ => 0.0,
    };
    Shot { frame, beat, begin, typed, along, opened: beat == Beat::Paper && t >= OPENED, names: matches!(beat, Beat::Settled | Beat::Travel | Beat::Paper) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Shot> {
        (0..FRAMES).map(|f| shot(f, 31, 0.42)).collect()
    }

    #[test]
    fn sixty_seconds_at_thirty_a_second() {
        assert_eq!((FPS, SECONDS, FRAMES), (30, 60, 1800));
        assert_eq!(all().len(), 1800);
    }

    #[test]
    fn the_beats_come_in_the_order_of_the_story_and_each_begins_once() {
        let shots = all();
        let mut order: Vec<Beat> = Vec::new();
        for s in &shots {
            if order.last() != Some(&s.beat) {
                order.push(s.beat);
            }
        }
        assert_eq!(order, [Beat::River, Beat::Sentence, Beat::Gathering, Beat::Flight, Beat::Settled, Beat::Travel, Beat::Paper, Beat::Home, Beat::Rest]);
        let begins: Vec<Begin> = shots.iter().filter_map(|s| s.begin).collect();
        assert_eq!(begins, [Begin::Gathering, Begin::Trip, Begin::Back], "the light changes shape three times, each once");
        // Each begins on the first picture of its beat.
        for s in shots.iter().filter(|s| s.begin.is_some()) {
            let before = &shots[s.frame - 1];
            assert_ne!(before.beat, s.beat, "{:?} begins at a beat's first picture", s.begin);
        }
    }

    #[test]
    fn the_sentence_is_typed_a_letter_at_a_time_and_then_stays() {
        let shots = all();
        let typed: Vec<usize> = shots.iter().filter(|s| s.beat == Beat::Sentence).map(|s| s.typed).collect();
        assert!(typed.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] <= 1), "never more than a letter a picture");
        assert_eq!(typed[0], 0);
        assert_eq!(*typed.iter().max().unwrap(), 31);
        let first_gathering = shots.iter().position(|s| s.beat == Beat::Gathering).unwrap();
        assert_eq!(shots[first_gathering - 1].typed, 31, "all of it is there when Enter is pressed");
        assert!(shots.iter().filter(|s| s.beat != Beat::Sentence).all(|s| s.typed == 0), "the line is only there while the sentence is typed; after Enter it is gone");
    }

    #[test]
    fn the_eye_goes_once_along_the_trip_from_the_start_to_the_end_and_never_back() {
        let shots = all();
        let travel: Vec<f32> = shots.iter().filter(|s| s.beat == Beat::Travel).map(|s| s.along).collect();
        assert!(travel.len() > 600, "{} pictures of travelling", travel.len());
        assert!(travel.windows(2).all(|w| w[1] >= w[0]), "it never goes back");
        assert!(travel[0] <= 0.001 && *travel.last().unwrap() >= 0.999, "from the first day to the last");
        assert!(shots.iter().filter(|s| matches!(s.beat, Beat::Flight | Beat::Settled)).all(|s| s.along == 0.0), "the eye is at the start while the land comes in");
    }

    #[test]
    fn a_paper_is_opened_its_lantern_comes_near_and_it_is_said() {
        let shots = all();
        let paper: Vec<&Shot> = shots.iter().filter(|s| s.beat == Beat::Paper).collect();
        assert!(paper.len() >= 180, "six seconds or more: {}", paper.len());
        assert!(paper[0].along >= 0.99, "it begins where the travelling ended: {}", paper[0].along);
        let last = paper.last().unwrap();
        assert!((last.along - 0.42).abs() < 1e-3, "the eye comes to the lantern's own moment: {}", last.along);
        assert!(paper.iter().filter(|s| s.opened).count() >= 120, "and it says what it opened for the last four seconds");
        assert!(shots.iter().filter(|s| s.beat != Beat::Paper).all(|s| !s.opened));
    }

    #[test]
    fn names_are_on_only_while_the_light_has_settled_on_the_trip() {
        for s in all() {
            let settled = matches!(s.beat, Beat::Settled | Beat::Travel | Beat::Paper);
            assert_eq!(s.names, settled, "frame {} ({:?})", s.frame, s.beat);
        }
    }

    #[test]
    fn the_light_has_time_to_finish_each_change_before_the_next_thing_is_shown() {
        let shots = all();
        let at = |b: Beat| (shots.iter().position(|s| s.beat == b).unwrap(), shots.iter().rposition(|s| s.beat == b).unwrap());
        // The flight in and the way home are 2.4 s (72 pictures) each, and the gathering is long enough to be seen.
        assert!(at(Beat::Flight).1 - at(Beat::Flight).0 + 1 >= 72);
        assert!(at(Beat::Home).1 - at(Beat::Home).0 + 1 >= 72);
        assert!(at(Beat::Gathering).1 - at(Beat::Gathering).0 + 1 >= 45);
    }

    #[test]
    fn a_frame_after_the_end_is_the_last_beat_and_a_short_sentence_still_fits() {
        assert_eq!(shot(FRAMES + 50, 5, 0.3).beat, Beat::Rest);
        let typed = (0..FRAMES).map(|f| shot(f, 5, 0.3).typed).max().unwrap();
        assert_eq!(typed, 5);
        assert_eq!(shot(0, 0, 0.3).typed, 0);
    }
}
