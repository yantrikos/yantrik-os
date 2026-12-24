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

/// What the speech engine says of its own transcript (Whisper's own two numbers): the average log probability
/// of the tokens it chose, and the probability it gave to "there is no speech here".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Confidence {
    pub avg_logprob: f32,
    pub no_speech_prob: f32,
}

/// What a transcript has to clear to be taken: at least this average log probability, at most this
/// no-speech probability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub min_avg_logprob: f32,
    pub max_no_speech_prob: f32,
}

/// The bar, from recordings. **Not measured yet**: this is filled from `tests/voice/collect_transcripts.sh`'s
/// report on the test machine, by the person who ran it, and from nowhere else.
pub const MEASURED_BAR: Option<Bar> = None;

/// Proof that a transcript came from a held key, was one whole utterance, and cleared the bar. It can be made
/// only by [`judge`], so a flag set elsewhere cannot stand for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sure(());

/// `Some` only when the utterance was whole, the engine scored it, both scores are numbers, and both clear the
/// bar. A missing bar, a missing score, a NaN: `None`.
pub fn judge(bar: Option<Bar>, said: Option<Confidence>, whole: bool) -> Option<Sure> {
    let (bar, said) = (bar?, said?);
    let numbers = [bar.min_avg_logprob, bar.max_no_speech_prob, said.avg_logprob, said.no_speech_prob];
    (whole
        && numbers.iter().all(|n| n.is_finite())
        && said.avg_logprob >= bar.min_avg_logprob
        && said.no_speech_prob <= bar.max_no_speech_prob)
        .then_some(Sure(()))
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
                        ("shell", "set_volume" | "set_mute" | "set_brightness" | "lock" | "set_do_not_disturb" | "set_dark_style" | "open_app")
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
