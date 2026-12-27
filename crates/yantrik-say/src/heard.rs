//! Speech heard while the push-to-talk key is held (#1945): what a transcript is allowed to become, and what is
//! said back.
//!
//! **Silence before a wrong act.** Speech is misheard, so less is taken than when typed: only a transcript that
//! came from a press of the key, is one whole utterance, and that the engine itself does not mark as unsure
//! ([`judge`]) is read at all, and what is read is the typed shape of one sentence ([`clean`]) and goes through
//! the same [`crate::answer`] as typing. Anything else is the mind's, as it is today.
//!
//! **The bar is measured, not guessed.** [`MEASURED_BAR`] is `None` until it is filled in from the collection
//! script's output (`tests/voice/collect_transcripts.sh`) on real recordings. While it is `None` nothing
//! spoken is taken, and every spoken sentence goes to the mind exactly as before.

/// What the speech engine says of its own transcript (Whisper's own numbers): the average log probability of
/// the tokens it chose, the probability it gave to "there is no speech here", and the lowest log probability
/// of any one token it chose (one doubtful word in "volume thirty" hides in an average).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Confidence {
    pub avg_logprob: f32,
    pub no_speech_prob: f32,
    pub min_token_logprob: f32,
}

/// What a transcript has to clear to be taken: at least this average log probability, at most this
/// no-speech probability, and, for a phrase with a number in it, at least this lowest single token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub min_avg_logprob: f32,
    pub max_no_speech_prob: f32,
    pub min_token_logprob: f32,
}

/// The bar, from recordings. **Not measured yet**: this is filled from `tests/voice/collect_transcripts.sh`'s
/// report on the test machine, by the person who ran it, and from nowhere else.
pub const MEASURED_BAR: Option<Bar> = None;

/// How long one frame of the detector is (the shell reads the microphone in tenths of a second).
pub const FRAME_MS: u32 = 100;
/// Quiet needed after the microphone is open and before the first word. The microphone opens after the press
/// (the first model load, the device), so a word spoken at once is cut: "Don't lock my computer" is heard as
/// "Lock my computer." and no score catches it.
pub const MIN_QUIET_BEFORE_MS: u32 = 200;
/// After the key is let go, the engine is given this much more, and what the device still holds: the last word
/// is often said as the key goes up. Long enough to hold two whole quiet frames (`capture::END_QUIET_FRAMES`)
/// wherever the last word ends in a frame, and some delay in the sound; at 250 ms half of the good holds were not sure.
pub const TAIL_MS: u32 = 400;

pub const NO_SPEECH_30S: &str = "I didn’t hear speech in 30 seconds. Try moving closer to the microphone.";

/// What to tell the person when a listening ended without any speech in it.
pub fn nothing_heard_said(ended: Ended) -> &'static str {
    match ended {
        Ended::Cap => NO_SPEECH_30S,
        _ => "I heard nothing.",
    }
}

/// A press shorter than this is "press, then talk": listen until speech ends, as before, and it is never sure. Longer
/// than a natural unhurried press of three keys (about half a second), and shorter than anyone says a sentence. The
/// microphone opens earlier than this (`shortcut::hold::TAP_MS`), so a hold loses nothing by it.
pub const SHORT_PRESS_MS: u32 = 700;

pub const NOT_READY: &str = "I wasn’t ready to listen yet. Hold the key again.";

/// A hold that was let go before the microphone was open (the speech model was still loading, or busy with the last
/// sentence). What was said is lost, and a microphone that opened now would hear what nobody meant: say
/// [`NOT_READY`]. A tap still listens, it is "press, then talk".
pub fn let_go_before_open(key: Key) -> bool {
    matches!(key, Key::Up { held_ms } if held_ms >= SHORT_PRESS_MS)
}

/// What the person used to speak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// The push-to-talk key.
    Shortcut,
    /// The Lens's microphone button: not the key, so never sure.
    MicButton,
}

/// How the listening ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The key was let go after being held.
    Released,
    /// The detector heard quiet after speech.
    Quiet,
    Cap,
    Cancel,
    InputClosed,
}

/// Whether this machine played a sound while the person spoke (a video, a page, our own speech).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Silent,
    Played,
    /// The shell could not tell. That is not silence.
    Unknown,
}

/// What the looks at the machine's sound, taken while it listened, add up to. Each look is whether anything was
/// playing (`None`: the shell could not ask). One look that heard a sound is a sound; no looks, or one that could
/// not ask and none that heard, is not silence.
pub fn sound_of(looks: impl IntoIterator<Item = Option<bool>>) -> Sound {
    let (mut any, mut unknown) = (false, false);
    let mut seen = false;
    for look in looks {
        seen = true;
        match look {
            Some(true) => any = true,
            Some(false) => {}
            None => unknown = true,
        }
    }
    if any {
        Sound::Played
    } else if unknown || !seen {
        Sound::Unknown
    } else {
        Sound::Silent
    }
}

/// What the shell saw of one listening. Whether it was one whole utterance is [`Listened::whole`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listened {
    pub via: Via,
    /// How long the key was held, when the shell saw it held; `None` when it cannot see the key.
    pub held_ms: Option<u32>,
    pub ended: Ended,
    /// Quiet between the microphone opening and the first speech ([`quiet_before`]); `None` when there was no
    /// speech or it is not known.
    pub quiet_before_ms: Option<u32>,
    pub sound: Sound,
    /// Speech was still going at the very end, after the [`TAIL_MS`] taken in past the release.
    pub speech_at_end: bool,
}

impl Listened {
    /// One whole utterance: the key was held ([`SHORT_PRESS_MS`] or more) and let go, there was quiet after the
    /// microphone opened and before the first word, and this machine played no sound. Anything else is not
    /// whole and goes to the mind.
    pub fn whole(&self) -> bool {
        self.via == Via::Shortcut
            && self.held_ms.is_some_and(|h| h >= SHORT_PRESS_MS)
            && self.ended == Ended::Released
            && self.quiet_before_ms.is_some_and(|q| q >= MIN_QUIET_BEFORE_MS)
            && self.sound == Sound::Silent
            && !self.speech_at_end
    }

    /// The listening of every recording the collection script makes: the key held, a second of quiet first.
    pub fn of_a_clean_hold() -> Self {
        Self { via: Via::Shortcut, held_ms: Some(1000), ended: Ended::Released, quiet_before_ms: Some(1000), sound: Sound::Silent, speech_at_end: false }
    }
}

/// Milliseconds of quiet before the first speech, from the frame the detector first heard speech in.
pub fn quiet_before(first_speech_frame: Option<usize>) -> Option<u32> {
    first_speech_frame.map(|f| (f as u32).saturating_mul(FRAME_MS))
}

/// How listening is going on: while the key is held, or until the detector hears quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
    Held,
    UntilQuiet,
}

/// What the shell knows of the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Down,
    Up { held_ms: u32 },
    /// The shell has no sight of the key (the global shortcut sends one event, at the release).
    Unseen,
}

/// How a listening starts, from what the shell knows of the key.
pub fn listen_for(key: Key) -> Listen {
    match key {
        Key::Down => Listen::Held,
        // Let go in the moment between the last look and this one: `step` ends it at once.
        Key::Up { held_ms } if held_ms >= SHORT_PRESS_MS => Listen::Held,
        Key::Up { .. } | Key::Unseen => Listen::UntilQuiet,
    }
}

/// One look at the listening. Held: only the release ends it (a pause of 0.8 s inside is not the end of the
/// sentence); a release under [`SHORT_PRESS_MS`] makes it a tap, which listens until speech ends as before.
/// `quiet_ended` is the detector saying speech ended.
pub fn step(listen: Listen, key: Key, quiet_ended: bool) -> (Listen, Option<Ended>) {
    let listen = match (listen, key) {
        (Listen::Held, Key::Up { held_ms }) if held_ms >= SHORT_PRESS_MS => return (Listen::Held, Some(Ended::Released)),
        (Listen::Held, Key::Up { .. } | Key::Unseen) => Listen::UntilQuiet,
        (l, _) => l,
    };
    match listen {
        Listen::Held => (Listen::Held, None),
        Listen::UntilQuiet => (Listen::UntilQuiet, quiet_ended.then_some(Ended::Quiet)),
    }
}

/// Proof that a transcript came from a held key, was one whole utterance, and cleared the bar. It can be made
/// only by [`judge`], so a flag set elsewhere cannot stand for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sure(());

/// `Some` only when the listening was whole, the engine scored the transcript, every score is a number, and
/// all clear the bar (the lowest token too, for a phrase with a number). A missing bar, a missing score, a NaN:
/// `None`.
pub fn judge(bar: Option<Bar>, said: Option<Confidence>, listened: &Listened, text: &str) -> Option<Sure> {
    let (bar, said) = (bar?, said?);
    let numbers = [bar.min_avg_logprob, bar.max_no_speech_prob, bar.min_token_logprob, said.avg_logprob, said.no_speech_prob];
    let word_ok = !has_number(text) || (said.min_token_logprob.is_finite() && said.min_token_logprob >= bar.min_token_logprob);
    (listened.whole()
        && numbers.iter().all(|n| n.is_finite())
        && said.avg_logprob >= bar.min_avg_logprob
        && said.no_speech_prob <= bar.max_no_speech_prob
        && word_ok)
        .then_some(Sure(()))
}

/// A number said in words or written in digits anywhere in the transcript.
pub fn has_number(text: &str) -> bool {
    const WORDS: [&str; 24] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
        "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "hundred", "thousand", "percent", "oh",
    ];
    text.chars().any(|c| c.is_ascii_digit())
        || text
            .to_lowercase()
            .split(|c: char| !c.is_alphabetic())
            .any(|w| WORDS.contains(&w) || TENS.contains(&w))
}

// ---- the collected rows, and what the bar has to separate ----

/// What the table says in place of a transcript the engine left empty. It has no score: an empty transcript is
/// not the best score there is.
pub const NOTHING_HEARD: &str = "<nothing heard>";

/// What a spoken row came to: the right act (the plan of the typed form), a wrong act (any other plan), or the
/// mind's (the lane does not read it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Right,
    Wrong,
    Mind,
}

/// `taken`: the lane reads the transcript as a command. `same`: the plan is the typed form's.
pub fn label(taken: bool, same: bool) -> Label {
    match (taken, same) {
        (false, _) => Label::Mind,
        (true, true) => Label::Right,
        (true, false) => Label::Wrong,
    }
}

/// One row of `spoken_transcripts.tsv`:
/// `id TAB kind TAB typed TAB transcript TAB avg_logprob TAB no_speech_prob TAB min_token_logprob TAB quiet_before_ms
/// TAB speech_at_end`: the last two are what the shell's own detector made of the recording (`-` for no speech).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub typed: String,
    pub transcript: String,
    /// `None` for nothing heard, or a score that is not a number.
    pub scores: Option<Confidence>,
    pub label: Label,
    /// Real quiet the shell's detector found before the first word; `None`: it heard no speech.
    pub quiet_before_ms: Option<u32>,
    /// The detector still heard speech in the last frame.
    pub speech_at_end: bool,
}

impl Row {
    /// What the shell makes of the recording: a clean hold with what its detector found. The shell refuses a row
    /// with too little quiet before the first word, no speech, or speech still going at the end.
    pub fn listened(&self) -> Listened {
        Listened { quiet_before_ms: self.quiet_before_ms, speech_at_end: self.speech_at_end, ..Listened::of_a_clean_hold() }
    }

    pub fn shell_refuses(&self) -> bool {
        !self.listened().whole()
    }


    pub fn nothing_heard(&self) -> bool {
        self.transcript == NOTHING_HEARD
    }
}

/// A row, or `None` for a comment or a line with fewer than nine fields. The label is [`Label::Mind`] until
/// the caller has read the transcript.
pub fn parse_row(line: &str) -> Option<Row> {
    if line.trim().is_empty() || line.starts_with('#') {
        return None;
    }
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() != 9 {
        return None;
    }
    let n = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    let scores = match (n(f[4]), n(f[5]), n(f[6])) {
        (Some(avg_logprob), Some(no_speech_prob), Some(min_token_logprob)) if f[3] != NOTHING_HEARD => {
            Some(Confidence { avg_logprob, no_speech_prob, min_token_logprob })
        }
        _ => None,
    };
    Some(Row { id: f[0].into(), kind: f[1].into(), typed: f[2].into(),
        transcript: f[3].into(),
        scores,
        label: Label::Mind,
        quiet_before_ms: f[7].trim().parse().ok(),
        speech_at_end: f[8].trim() == "1",
    })
}

/// What the row comes to when it is judged with the bar, and not before it: below the bar it is the mind's,
/// whatever it would have been. A recording of the table is a clean hold.
pub fn effective(bar: Option<Bar>, row: &Row) -> Label {
    if judge(bar, row.scores, &row.listened(), &row.transcript).is_some() {
        row.label
    } else {
        Label::Mind
    }
}

/// What the bar must separate: the best score among the wrong acts, and how many right acts are above it.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub rows: usize,
    /// Rows the shell's detector refuses (no quiet before, no speech, speech at the end): the mind's, apart.
    pub shell_refused: usize,
    /// Rows of the cut kind that the shell's detector accepted. They decide the bar like any other: a soft first
    /// syllable can pass for quiet, and "Unmute" is then "Mute".
    pub cut_accepted: usize,
    /// What would have been a wrong act had the detector not refused it: not in the bar, but to be seen.
    pub refused_wrong_acts: Vec<String>,
    /// Every wrong act, with its transcript and scores.
    pub wrong_acts: Vec<String>,
    pub nothing_heard: usize,
    pub right: usize,
    pub wrong: usize,
    pub mind: usize,
    pub best_wrong_avg_logprob: Option<f32>,
    pub best_wrong_min_token_logprob: Option<f32>,
    pub lowest_wrong_no_speech_prob: Option<f32>,
    pub right_above_avg: usize,
    pub right_with_number: usize,
    pub right_with_number_above_both: usize,
}

impl Report {
    pub fn share_above_avg(&self) -> Option<f64> {
        (self.best_wrong_avg_logprob.is_some() && self.right > 0).then(|| self.right_above_avg as f64 / self.right as f64)
    }
}

pub fn report(rows: &[Row]) -> Report {
    // A row the shell refuses is not a right act or a wrong act: it does not decide the bar. Every other row does.
    let decides = |r: &&Row| !r.nothing_heard() && !r.shell_refuses();
    let said = |r: &Row| match r.scores {
        Some(c) => format!("{}  typed {:?}  heard {:?}  avg {:.3}  no-speech {:.3}  lowest token {:.3}", r.id, r.typed, r.transcript, c.avg_logprob, c.no_speech_prob, c.min_token_logprob),
        None => format!("{}  typed {:?}  heard {:?}", r.id, r.typed, r.transcript),
    };
    let scored = |l: Label| rows.iter().filter(decides).filter(move |r| r.label == l);
    let wrong = || scored(Label::Wrong).filter_map(|r| r.scores);
    let best_wrong_avg_logprob = wrong().map(|c| c.avg_logprob).reduce(f32::max);
    let best_wrong_min_token_logprob = wrong().map(|c| c.min_token_logprob).reduce(f32::max);
    let lowest_wrong_no_speech_prob = wrong().map(|c| c.no_speech_prob).reduce(f32::min);
    let right: Vec<&Row> = scored(Label::Right).collect();
    let above = |r: &Row| match (r.scores, best_wrong_avg_logprob) {
        (Some(c), Some(best)) => c.avg_logprob > best,
        _ => false,
    };
    let numbered: Vec<&Row> = right.iter().copied().filter(|r| has_number(&r.transcript)).collect();
    Report {
        rows: rows.len(),
        shell_refused: rows.iter().filter(|r| !r.nothing_heard() && r.shell_refuses()).count(),
        cut_accepted: rows.iter().filter(decides).filter(|r| r.kind == "cut").count(),
        refused_wrong_acts: rows.iter().filter(|r| !r.nothing_heard() && r.shell_refuses() && r.label == Label::Wrong).map(said).collect(),
        wrong_acts: scored(Label::Wrong).map(said).collect(),
        nothing_heard: rows.iter().filter(|r| r.nothing_heard()).count(),
        right: right.len(),
        wrong: scored(Label::Wrong).count(),
        mind: scored(Label::Mind).count(),
        best_wrong_avg_logprob,
        best_wrong_min_token_logprob,
        lowest_wrong_no_speech_prob,
        right_above_avg: right.iter().copied().filter(|r| above(r)).count(),
        right_with_number: numbered.len(),
        right_with_number_above_both: numbered
            .iter()
            .copied()
            .filter(|r| above(r) && matches!((r.scores, best_wrong_min_token_logprob), (Some(c), Some(m)) if c.min_token_logprob > m))
            .count(),
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "rows: {}; nothing heard: {} (counted apart, no score)", self.rows, self.nothing_heard)?;
        writeln!(f, "right acts: {}; wrong acts: {}; the mind's: {}", self.right, self.wrong, self.mind)?;
        writeln!(f, "refused by the shell's detector: {} (the mind's); cut rows it accepted: {}", self.shell_refused, self.cut_accepted)?;
        for w in &self.wrong_acts {
            writeln!(f, "wrong act: {w}")?;
        }
        for w in &self.refused_wrong_acts {
            writeln!(f, "refused by the detector, else a wrong act: {w}")?;
        }
        match self.best_wrong_avg_logprob {
            None => writeln!(f, "no wrong act in the table: there is nothing to separate the right acts from, and no bar can be read from it")?,
            Some(best) => {
                writeln!(
                    f,
                    "best wrong act: avg_logprob {best:.3}, lowest-token {:.3}; lowest no_speech_prob of a wrong act {:.3}",
                    self.best_wrong_min_token_logprob.unwrap_or(f32::NAN),
                    self.lowest_wrong_no_speech_prob.unwrap_or(f32::NAN)
                )?;
                writeln!(
                    f,
                    "right acts above the best wrong act's avg_logprob: {} of {} ({:.0}%)",
                    self.right_above_avg,
                    self.right,
                    100.0 * self.share_above_avg().unwrap_or(0.0)
                )?;
                writeln!(
                    f,
                    "right acts with a number above the best wrong act on both avg_logprob and lowest token: {} of {}",
                    self.right_with_number_above_both, self.right_with_number
                )?;
            }
        }
        write!(f, "the bar is set from this by a person; these are synthetic voices, not a person")
    }
}

const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const ONES: [&str; 9] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/// Phrases that take a level, at the start of the sentence.
const LEVELS: [&str; 4] = ["volume ", "brightness ", "set the volume to ", "set the brightness to "];

/// A transcript as the typed sentence it would be, or `None` when it is not one sentence.
///
/// * One sentence: a final `.`, `!` or `?` is the only mark that ends one; any other inside is two sentences.
/// * "thirty five" is "thirty-five" and "eighty percent" is "eighty%", in a level only.
/// * The engine's comma before "to my" ("Add oat milk, to my party list") goes. Any other comma stays, so no
///   phrase fits it and the mind has the sentence.
/// * A question mark goes only from the calendar question; anywhere else it stays and matches nothing.
pub fn clean(transcript: &str) -> Option<String> {
    let text = transcript.trim();
    let body = text.trim_end_matches(['.', '!', '?']);
    if body.trim().is_empty() || text.chars().any(|c| c.is_control()) || body.contains(['.', '!', '?', '\u{ff1f}']) {
        return None;
    }
    let lower = body.to_lowercase();
    let calendar = ["what's on my calendar", "what is on my calendar", "whats on my calendar"].iter().any(|p| lower.starts_with(p));
    let ends_in_question = text.ends_with('?');
    let mut out = if text.ends_with("..") || text.ends_with("?.") || text.ends_with(".?") || text.ends_with("!?") {
        return None;
    } else if ends_in_question && calendar {
        body.to_string()
    } else {
        text.to_string()
    };
    if out.matches(", to my ").count() == 1 {
        out = out.replacen(", to my ", " to my ", 1);
    }
    if LEVELS.iter().any(|p| lower.starts_with(p)) {
        out = join_numbers(&out);
    }
    Some(out)
}

/// "thirty five" to "thirty-five", and "eighty percent" to "eighty%".
fn join_numbers(sentence: &str) -> String {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let (w, tail) = split_marks(words[i]);
        let next = words.get(i + 1).map(|n| split_marks(n));
        let is_ten = TENS.contains(&w.to_lowercase().as_str());
        let mut joined = None;
        if is_ten && tail.is_empty() {
            if let Some((n, t)) = next {
                if ONES.contains(&n.to_lowercase().as_str()) {
                    joined = Some(format!("{w}-{n}{t}"));
                }
            }
        }
        match joined {
            Some(j) => {
                out.push(j);
                i += 2;
            }
            None => {
                out.push(words[i].to_string());
                i += 1;
            }
        }
    }
    // "percent" after a number said as words or digits.
    let mut res: Vec<String> = Vec::new();
    for w in out {
        let (word, marks) = split_marks(&w);
        if word.eq_ignore_ascii_case("percent") && marks.chars().all(|c| matches!(c, '.' | '!' | '?')) {
            if let Some(prev) = res.last_mut() {
                if !prev.ends_with('%') && crate::words::number(&prev.to_lowercase()).is_some() {
                    prev.push('%');
                    prev.push_str(marks);
                    continue;
                }
            }
        }
        res.push(w);
    }
    res.join(" ")
}

/// A word and the marks at its end.
fn split_marks(w: &str) -> (&str, &str) {
    let at = w.trim_end_matches(['.', '!', '?']).len();
    w.split_at(at)
}

/// What the person has on the screen when something is said aloud.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub locked: bool,
    /// Shared, mirrored or recorded. A shell that cannot tell says `true`.
    pub shared_or_recorded: bool,
}

/// What the lane would say aloud, as the aloud-words function reads it.
pub enum Said<'a> {
    /// A plan done: its steps as (app, action), and the line it would show.
    Plan { steps: &'a [(&'a str, &'a str)], done: &'a str },
    /// A fixed Settings instruction. Never a path, a value, or the speaker's words.
    Setting(&'static str),
    /// A day of the calendar, read in full.
    Day(&'a str),
    /// A step did not settle.
    Stopped,
}

/// The short line said aloud, only because the person spoke; `None` is silence. Never the text or the title of a
/// note, and never anything on a locked screen; the calendar in full only when nothing is shared or recorded.
pub fn aloud(said: &Said<'_>, screen: Screen) -> Option<String> {
    if screen.locked {
        return None;
    }
    match said {
        Said::Setting(words) => Some((*words).to_string()),
        Said::Stopped => Some("I could not do that.".into()),
        Said::Day(words) => Some(if screen.shared_or_recorded { "It is on your screen.".into() } else { (*words).to_string() }),
        Said::Plan { steps, done } => {
            let notes = steps.iter().any(|(app, _)| *app == "notes");
            if notes {
                // A note's words or its name are not said in a room that may hold others.
                if screen.shared_or_recorded {
                    return None;
                }
                return if steps.contains(&("notes", "append")) {
                    Some("Added.".into())
                } else if steps.contains(&("notes", "open_note")) {
                    Some("Opened.".into())
                } else {
                    None
                };
            }
            let known = !steps.is_empty()
                && steps.iter().all(|s| {
                    matches!(
                        *s,
                        ("shell", "set_volume" | "set_mute" | "set_brightness" | "lock" | "show_desktop" | "set_do_not_disturb" | "set_dark_style" | "open_app")
                    )
                });
            known.then(|| (*done).to_string())
        }
    }
}

/// The line for an item added by voice: what was heard, then what was done. The words may be misheard, and the
/// person reads them to see so.
pub fn heard_line(transcript: &str, done: &str) -> String {
    let heard = transcript.trim().trim_end_matches(['.', '!', '?']);
    format!("I heard \u{201c}{heard}\u{201d}. {done}")
}

#[cfg(test)]
mod tests {
    include!("heard_tests.rs");
}
