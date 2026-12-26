//! The app's half: one line at a time from the standard input, bounded, and nothing believed that is not in shape.

use std::io::{BufRead, BufReader, Read};
use yantrik_river::record::{tidy, MAX_LINE_CHARS};
use yantrik_river::{Day, Moment};

use crate::trip::{read_nothing, read_trip, NothingShown, TripShown};
use crate::wire::{kind_of, Line};
use crate::{MAX_KNOTS, MAX_LINE, VERSION};

/// A day as the app holds it: the picture's input and, for each knot, its sentence and the number to hand back.
#[derive(Clone, Debug)]
pub struct Frame {
    pub seq: u64,
    pub day: Day,
    pub lines: Vec<String>,
    /// For each knot: its short name, when it ends, and what is said when it is chosen.
    pub names: Vec<String>,
    pub ends: Vec<Option<f32>>,
    /// For each knot: it is an event that began before today.
    pub carried: Vec<bool>,
    pub more: Vec<String>,
    pub opens: Vec<u32>,
    /// For each knot: the shell can open the real thing behind it.
    pub openable: Vec<bool>,
    pub unreadable: Vec<String>,
    pub summary: String,
    /// The person asked for Reduce motion.
    pub reduce_motion: bool,
}

impl PartialEq for Frame {
    fn eq(&self, o: &Frame) -> bool {
        let moments = |f: &Frame| f.day.moments.iter().map(|m| (m.at, m.kind, m.waits)).collect::<Vec<_>>();
        self.seq == o.seq
            && self.day.now == o.day.now
            && self.day.flow == o.day.flow
            && moments(self) == moments(o)
            && self.lines == o.lines
            && self.names == o.names
            && self.ends == o.ends
            && self.carried == o.carried
            && self.more == o.more
            && self.opens == o.opens
            && self.openable == o.openable
            && self.unreadable == o.unreadable
            && self.summary == o.summary
            && self.reduce_motion == o.reduce_motion
    }
}

/// Why a line was dropped. The app says it; it never stops for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    TooLong,
    Unreadable,
    Version,
    Shape,
    TooManyKnots,
    Stale,
    /// A day came after Private mode and before the shell said `live`.
    AfterPrivate,
}

impl Dropped {
    pub fn words(self) -> &'static str {
        match self {
            Dropped::TooLong => "A line from the desktop was too long and was left out.",
            Dropped::Unreadable => "A line from the desktop could not be read and was left out.",
            Dropped::Version => "A line from the desktop was of a kind this app does not know and was left out.",
            Dropped::Shape => "A line from the desktop was not in the shape expected and was left out.",
            Dropped::TooManyKnots => "A line from the desktop held too many points and was left out.",
            Dropped::Stale => "An older day arrived after a newer one and was left out.",
            Dropped::AfterPrivate => "A day arrived while Private mode was on and was left out.",
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum Heard {
    Day(Frame),
    /// The shell says Private mode is on.
    Private,
    /// The shell says Private mode is over: days are taken again.
    Live,
    Dropped(Dropped),
    /// The pipe closed: nobody will write again.
    Closed,
    /// The shell has heard what the person typed and is looking, for look number so-and-so (#1985).
    Looking(u64),
    /// The person said a trip somewhere else than in the app: the light lets go at once, for this look (#1985). The words are what
    /// was said, at most 200 characters; the app keeps them nowhere.
    Go { look: u64, text: String },
    /// What was typed is a trip.
    Trip(TripShown),
    /// What was typed is not one the records have: a sentence, and what to open.
    Nothing(NothingShown),
    /// The shell has put the trip away (the lock): the picture goes home. Nothing rides on it.
    River,
}

pub struct Reader<R: Read> {
    from: BufReader<R>,
    last_seq: u64,
    /// After a `private` and until a `live`: no day is taken, however it arrives.
    private: bool,
}

impl<R: Read> Reader<R> {
    pub fn new(from: R) -> Reader<R> {
        Reader { from: BufReader::new(from), last_seq: 0, private: false }
    }

    /// The next thing the shell said. Blocks until a line is whole or the pipe closes.
    pub fn next_heard(&mut self) -> Heard {
        loop {
            let mut line: Vec<u8> = Vec::new();
            let mut too_long = false;
            let mut ended = false;
            loop {
                let buf = match self.from.fill_buf() {
                    Ok(b) => b,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        ended = true;
                        break;
                    }
                };
                if buf.is_empty() {
                    ended = true;
                    break;
                }
                let (take, found) = match buf.iter().position(|b| *b == b'\n') {
                    Some(p) => (p, true),
                    None => (buf.len(), false),
                };
                if !too_long {
                    if line.len() + take > MAX_LINE {
                        too_long = true;
                        line.clear();
                    } else {
                        line.extend_from_slice(&buf[..take]);
                    }
                }
                self.from.consume(take + usize::from(found));
                if found {
                    break;
                }
            }
            if too_long {
                return Heard::Dropped(Dropped::TooLong);
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.iter().all(|b| b.is_ascii_whitespace()) {
                if ended {
                    return Heard::Closed;
                }
                continue;
            }
            return self.parse(&line);
        }
    }

    fn parse(&mut self, bytes: &[u8]) -> Heard {
        let Ok(text) = std::str::from_utf8(bytes) else { return Heard::Dropped(Dropped::Unreadable) };
        let Ok(line) = serde_json::from_str::<Line>(text) else { return Heard::Dropped(Dropped::Unreadable) };
        if line.v != VERSION {
            return Heard::Dropped(Dropped::Version);
        }
        match line.say.as_str() {
            "private" => {
                if line.is_bare() {
                    self.private = true;
                    Heard::Private
                } else {
                    Heard::Dropped(Dropped::Shape)
                }
            }
            "live" => {
                if line.is_bare() {
                    self.private = false;
                    Heard::Live
                } else {
                    Heard::Dropped(Dropped::Shape)
                }
            }
            "river" if !line.is_bare() => Heard::Dropped(Dropped::Shape),
            "go" if line.look.is_none() || line.text.as_ref().map_or(true, |t| t.trim().is_empty() || t.chars().count() > crate::host::LOOK_CHARS) || !line.is_bare_but_look_and_text() => Heard::Dropped(Dropped::Shape),
            "go" if self.private => Heard::Dropped(Dropped::AfterPrivate),
            "go" => Heard::Go { look: line.look.unwrap_or(0), text: line.text.unwrap_or_default() },
            "looking" if !line.is_bare_but_look() || line.look.is_none() => Heard::Dropped(Dropped::Shape),
            "looking" if self.private => Heard::Dropped(Dropped::AfterPrivate),
            "looking" => Heard::Looking(line.look.unwrap_or(0)),
            "river" => Heard::River,
            "trip" | "nothing" if self.private => Heard::Dropped(Dropped::AfterPrivate),
            "trip" => read_trip(line).map_or_else(Heard::Dropped, Heard::Trip),
            "nothing" => read_nothing(line).map_or_else(Heard::Dropped, Heard::Nothing),
            "day" => self.day(line),
            _ => Heard::Dropped(Dropped::Shape),
        }
    }

    fn day(&mut self, line: Line) -> Heard {
        if self.private {
            return Heard::Dropped(Dropped::AfterPrivate);
        }
        let (Some(seq), Some(now), Some(flow), Some(knots), Some(unreadable), Some(summary)) =
            (line.seq, line.now, line.flow, line.knots, line.unreadable, line.summary)
        else {
            return Heard::Dropped(Dropped::Shape);
        };
        if knots.len() > MAX_KNOTS {
            return Heard::Dropped(Dropped::TooManyKnots);
        }
        let minute = |m: f32| (0.0..1440.0).contains(&m);
        if flow.len() != 96 || !minute(now) || knots.iter().any(|k| !minute(k.at) || kind_of(&k.kind).is_none()) {
            return Heard::Dropped(Dropped::Shape);
        }
        if seq <= self.last_seq {
            return Heard::Dropped(Dropped::Stale);
        }
        self.last_seq = seq;
        let mut quarters = [0.0f32; 96];
        for (q, f) in quarters.iter_mut().zip(&flow) {
            *q = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
        }
        let moments = knots.iter().map(|k| Moment { at: k.at, kind: kind_of(&k.kind).expect("checked"), waits: k.waits }).collect();
        Heard::Day(Frame {
            seq,
            day: Day { now, flow: quarters, moments },
            lines: knots.iter().map(|k| k.line.clone()).collect(),
            names: knots.iter().map(|k| tidy(&k.name, MAX_LINE_CHARS)).collect(),
            ends: knots.iter().map(|k| k.end.filter(|e| minute(*e))).collect(),
            carried: knots.iter().map(|k| k.carried).collect(),
            more: knots.iter().map(|k| tidy(&k.more, MAX_LINE_CHARS)).collect(),
            opens: knots.iter().map(|k| k.open).collect(),
            openable: knots.iter().map(|k| k.openable).collect(),
            unreadable,
            summary,
            reduce_motion: line.calm.unwrap_or(false),
        })
    }
}

/// What was said is the person's own words: `Debug` says that a trip was said and for which look, and none of the words.
impl std::fmt::Debug for Heard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Heard::Day(x) => f.debug_tuple("Day").field(x).finish(),
            Heard::Private => f.write_str("Private"),
            Heard::Live => f.write_str("Live"),
            Heard::Dropped(x) => f.debug_tuple("Dropped").field(x).finish(),
            Heard::Closed => f.write_str("Closed"),
            Heard::Looking(n) => f.debug_tuple("Looking").field(n).finish(),
            Heard::Go { look, .. } => f.debug_struct("Go").field("look", look).finish_non_exhaustive(),
            Heard::Trip(x) => f.debug_tuple("Trip").field(x).finish(),
            Heard::Nothing(x) => f.debug_tuple("Nothing").field(x).finish(),
            Heard::River => f.write_str("River"),
        }
    }
}
