//! The shell's half: when to write, what to write, and what a number the app writes back was for.

use std::collections::VecDeque;
use yantrik_river::record::{tidy, Built, Guard, Origin, MAX_LINE_CHARS};

use crate::wire::{kind_word, KnotLine, Line};
use yantrik_trip::{Found, Of};
use crate::{EVERY_SECONDS, MAX_KNOTS, MAX_LINE, VERSION};

/// What the app writes on its standard output to open the real thing behind a knot.
pub struct Handed;

impl Handed {
    /// `trip <trip> <number>` and a newline: the trip's number and the number the shell gave that place or thing.
    pub fn trip_line(seq: u64, open: u32) -> String {
        format!("trip {seq} {open}\n")
    }

    /// `open <day> <knot>` and a newline: the day's number and the number the shell gave that knot.
    pub fn line(seq: u64, open: u32) -> String {
        format!("open {seq} {open}\n")
    }
}

/// The shell heard what was typed and is looking for look number `look`: nothing else rides on it.
pub fn looking(look: u64) -> String {
    encode(&Line { v: VERSION, say: "looking".into(), look: Some(look), ..Line::default() })
}
/// The numbers of the looks the shell starts itself (a trip said from anywhere) begin here: apart from the ones the app asks for.
pub const GO_LOOKS_FROM: u64 = 1 << 32;

/// The shell was told a trip in the person's own words, and the Resident is to go to it (#1985): the person's words ride on this
/// one line, on the pipe and nowhere else, and the app lets the light go at once. Nothing else rides on it.
pub fn go_line(look: u64, text: &str) -> String {
    encode(&Line { v: VERSION, say: "go".into(), look: Some(look), text: Some(text.to_string()), ..Line::default() })
}

/// The shell put the trip away: the picture goes home. Nothing rides on it either.
pub const RIVER: &str = r#"{"v":1,"say":"river"}"#;

/// What a number in a trip opens, once the shell has handed it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    /// A place: the Calendar.
    Calendar,
    /// A note: the Notes app, as a promise read from a note opens it.
    Note,
    /// A file: the person's own default for it.
    File(std::path::PathBuf),
}

/// What the app said on its standard output.
#[derive(PartialEq, Eq)]
pub enum Asked {
    /// A knot of the day.
    Open(Origin),
    /// A place or a thing of the trip showing: what its number was handed out for.
    Trip(Opening),
    /// What was typed, to look for (never logged), the number of this look, and the line to write back at once. A look replaces
    /// the one before it: what the shell finds for the one before is no longer written.
    /// `live` is the line that says Private mode is over, to write before `looking` when it was the last thing told (a go only).
    Look { look: u64, text: String, looking: String, live: Option<String> },
    /// Nothing the shell handed out, or too many, too long, or not in this state.
    Nothing,
}

/// What was typed is the person's own words: `Debug` says that a look was asked, and for which number, and none of the words.
impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Asked::Open(o) => f.debug_tuple("Open").field(o).finish(),
            Asked::Trip(o) => f.debug_tuple("Trip").field(o).finish(),
            Asked::Look { look, .. } => f.debug_struct("Look").field("look", look).finish_non_exhaustive(),
            Asked::Nothing => f.write_str("Nothing"),
        }
    }
}

/// What the app writes back is bounded too: a line is at most this many characters, and at most [`OUT_PER_SECOND`] lines
/// go out in a second; more are dropped, not queued. The shell holds the app to the same: at most [`OPENS_PER_SECOND`] numbers
/// to open in a second, and a line of at most [`IN_LINE_BYTES`] bytes (`crate::lines`).
pub const OUT_LINE_CHARS: usize = 200;
pub const OUT_PER_SECOND: usize = 4;
pub const OPENS_PER_SECOND: usize = 4;
/// A line from the app is at most this long (bytes, without its newline): 4 KB.
pub const IN_LINE_BYTES: usize = 4096;

/// What is said when what was typed names no trip.
pub const NOT_A_TRIP: &str = "I did not find a trip in that. Try: the Bangalore trip.";

/// The app's side of that bound.
#[derive(Default)]
pub struct Outbox {
    sent: VecDeque<u64>,
    looked: Option<u64>,
    /// The number of the last look asked for.
    looks: u64,
}

/// What the person typed is at most this many characters, and goes at most once a second.
pub const LOOK_CHARS: usize = 200;
pub const LOOK_EVERY_MS: u64 = 1000;

impl Outbox {
    pub fn new() -> Outbox {
        Outbox::default()
    }

    /// The number of the look and the line that asks the shell to look for what the person typed, if it may go out at `now_ms`:
    /// something is typed, it is at most [`LOOK_CHARS`] characters, and the last was at least a second ago. Each look has the
    /// next number. The words are not kept anywhere here.
    pub fn look(&mut self, text: &str, now_ms: u64) -> Option<(u64, String)> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > LOOK_CHARS || self.looked.is_some_and(|t| now_ms.saturating_sub(t) < LOOK_EVERY_MS) {
            return None;
        }
        self.looked = Some(now_ms);
        self.looks += 1;
        let line = Line { v: VERSION, say: "look".into(), text: Some(text.to_string()), look: Some(self.looks), ..Line::default() };
        Some((self.looks, format!("{}\n", encode(&line))))
    }

    /// `line` if it may go out at `now_ms` (any steady clock, in milliseconds); `None` when it is too long or the
    /// second is full. A line that is dropped does not count against the second.
    pub fn send(&mut self, line: String, now_ms: u64) -> Option<String> {
        if line.chars().count() > OUT_LINE_CHARS {
            return None;
        }
        while self.sent.front().is_some_and(|t| now_ms.saturating_sub(*t) >= 1000) {
            self.sent.pop_front();
        }
        if self.sent.len() >= OUT_PER_SECOND {
            return None;
        }
        self.sent.push_back(now_ms);
        Some(line)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Open,
    Private,
}

/// One per started app. Nothing in it reaches the disk or the network: the caller writes the line it returns.
pub struct Host {
    seq: u64,
    mode: Option<Mode>,
    last_body: String,
    last_at: u64,
    calm: bool,
    /// The app was told Private mode is on and has not yet been told it is over.
    told_private: bool,
    /// The latest two days the shell wrote: what each number it handed out was for.
    handed: VecDeque<(u64, Vec<Option<Origin>>)>,
    /// The trip last written and what each number in it opens; gone with Private mode and the lock.
    trip: Option<(u64, Vec<Opening>)>,
    trip_seq: u64,
    looked: Option<u64>,
    /// The look the person is waiting for: the last that was asked. What is found for another is not written.
    current_look: Option<u64>,
    /// When the numbers to open came in (ms): at most [`OPENS_PER_SECOND`] in a second.
    opened: VecDeque<u64>,
    /// The last time the shell sent the app to a trip (ms), and the number of the last go.
    went: Option<u64>,
    goes: u64,
}

impl Default for Host {
    fn default() -> Self {
        Host::new()
    }
}

impl Host {
    pub fn new() -> Host {
        Host { seq: 0, mode: None, last_body: String::new(), last_at: 0, calm: false, told_private: false, handed: VecDeque::new(), trip: None, trip_seq: 0, looked: None, current_look: None, opened: VecDeque::new(), went: None, goes: 0 }
    }

    /// The line with content to write now (the day, or the one that says Private mode is on), or `None`: the last of
    /// [`Host::lines`]. `now` is seconds on any steady clock.
    pub fn offer(&mut self, now: u64, guard: Guard, built: &Built) -> Option<String> {
        self.offer_with(now, guard, built, &|_| true)
    }

    /// [`Host::offer`], saying which knots the shell can open the real thing behind. A number for one it cannot
    /// does nothing, as one it never handed out does nothing.
    pub fn offer_with(&mut self, now: u64, guard: Guard, built: &Built, openable: &dyn Fn(Origin) -> bool) -> Option<String> {
        self.lines(now, guard, built, openable).pop()
    }

    /// What to write now, each a line of its own, for a `built` made while `guard` was the case. `recheck` is the
    /// shell's own look at Private mode and the lock, asked once more here, right before anything is written and
    /// under the same hold on this host as the write: reading the calendar can take seconds, and Private mode may have
    /// begun in them. Whatever it says then is what counts, and `built` is not used if it is not `Open`.
    pub fn offer_checked(&mut self, now: u64, guard: Guard, built: &Built, openable: &dyn Fn(Origin) -> bool, recheck: &dyn Fn() -> Guard) -> Vec<String> {
        let effective = if guard == Guard::Open { recheck() } else { guard };
        self.lines(now, effective, built, openable)
    }

    /// Locked: nothing is written, and the next open day is written at once. Private: one line that says so, at
    /// once, and nothing else until it is off; what was handed out is forgotten. The end of Private mode is a line of
    /// its own (`live`) before the first day after it: the app takes no day until it has heard it. Open: the first day
    /// at once, then a changed day at most every [`EVERY_SECONDS`], and an unchanged day again after as long (an app that hid its day for a Private mode the shell never saw shows it again).
    pub fn lines(&mut self, now: u64, guard: Guard, built: &Built, openable: &dyn Fn(Origin) -> bool) -> Vec<String> {
        match guard {
            Guard::Locked => {
                self.forget();
                // A trip that was showing goes home: one line that carries nothing.
                if self.trip.take().is_some() { vec![RIVER.to_string()] } else { Vec::new() }
            }
            Guard::Private => {
                self.handed.clear();
                self.trip = None;
                if self.mode == Some(Mode::Private) {
                    return Vec::new();
                }
                self.mode = Some(Mode::Private);
                self.told_private = true;
                self.last_body.clear();
                vec![encode(&Line { v: VERSION, say: "private".into(), ..Line::default() })]
            }
            Guard::Open => {
                let (mut line, mut origins) = day_line(built, openable);
                line.calm = self.calm.then_some(true);
                let body = encode(&line);
                if self.mode == Some(Mode::Open) && now.saturating_sub(self.last_at) < EVERY_SECONDS {
                    return Vec::new();
                }
                self.seq += 1;
                line.seq = Some(self.seq);
                let mut text = encode(&line);
                // Over the bound: the farthest knots go first.
                while text.len() > MAX_LINE {
                    let knots = line.knots.as_mut().expect("a day has knots");
                    if knots.is_empty() {
                        return Vec::new();
                    }
                    let drop = (knots.len() / 8).max(1);
                    let now_at = built.day.now;
                    let mut order: Vec<usize> = (0..knots.len()).collect();
                    order.sort_by(|a, b| (knots[*b].at - now_at).abs().total_cmp(&(knots[*a].at - now_at).abs()));
                    let mut gone: Vec<usize> = order.into_iter().take(drop).collect();
                    gone.sort_unstable_by(|a, b| b.cmp(a));
                    for i in gone {
                        knots.remove(i);
                        origins.remove(i);
                    }
                    for (n, k) in knots.iter_mut().enumerate() {
                        k.open = n as u32;
                    }
                    line.summary = Some(shown(built, knots.len()));
                    text = encode(&line);
                }
                self.mode = Some(Mode::Open);
                self.last_body = body;
                self.last_at = now;
                self.handed.push_back((self.seq, origins));
                while self.handed.len() > 2 {
                    self.handed.pop_front();
                }
                let mut out = Vec::with_capacity(2);
                if std::mem::take(&mut self.told_private) {
                    out.push(encode(&Line { v: VERSION, say: "live".into(), ..Line::default() }));
                }
                out.push(text);
                out
            }
        }
    }

    /// Reduce motion, as the person set it. It goes in the next day's line.
    pub fn set_reduce_motion(&mut self, on: bool) {
        self.calm = on;
    }

    fn forget(&mut self) {
        self.handed.clear();
        self.mode = None;
        self.last_body.clear();
    }

    /// The person said a trip somewhere else than in the app (the Ask field, a held key): the app is to go to it. Taken only when
    /// `guard` is Open, for one line of at most [`LOOK_CHARS`] characters, at most once a second. It is a look like the ones the app
    /// asks for, with a number of its own: it replaces the look before it, and what the shell finds for it is written for it. The
    /// line to write is in `looking`; the caller finds the trip as for any look.
    pub fn go(&mut self, text: &str, now_ms: u64, guard: Guard) -> Asked {
        let text = text.trim();
        if guard != Guard::Open || text.is_empty() || text.chars().count() > LOOK_CHARS || text.contains(|c: char| c.is_control()) || self.went.is_some_and(|t| now_ms.saturating_sub(t) < LOOK_EVERY_MS) {
            return Asked::Nothing;
        }
        self.went = Some(now_ms);
        self.goes += 1;
        let look = GO_LOOKS_FROM + self.goes;
        self.current_look = Some(look);
        // Private mode was the last thing the app was told: it takes nothing until it hears that it is over.
        let live = std::mem::take(&mut self.told_private).then(|| encode(&Line { v: VERSION, say: "live".into(), ..Line::default() }));
        Asked::Look { look, text: text.to_string(), looking: go_line(look, text), live }
    }

    /// What a line the app wrote on its standard output asks. Nothing is taken unless `guard` is Open (Private mode, the lock and
    /// the switch off give nothing, a number to open included). A look is taken at most once a second and at most
    /// [`LOOK_CHARS`] characters; a number to open at most [`OPENS_PER_SECOND`] in a second; anything else the shell did not hand
    /// out is nothing.
    pub fn asked(&mut self, said: &str, now_ms: u64, guard: Guard) -> Asked {
        if guard != Guard::Open {
            return Asked::Nothing;
        }
        let said = said.trim_end_matches(['\n', '\r']);
        if said.starts_with('{') {
            let Ok(line) = serde_json::from_str::<Line>(said) else { return Asked::Nothing };
            let (true, "look", Some(text), Some(look)) = (line.v == VERSION, line.say.as_str(), line.text, line.look) else { return Asked::Nothing };
            let text = text.trim().to_string();
            if text.is_empty() || text.chars().count() > LOOK_CHARS || self.looked.is_some_and(|t| now_ms.saturating_sub(t) < LOOK_EVERY_MS) {
                return Asked::Nothing;
            }
            self.looked = Some(now_ms);
            // This look replaces the one before it; what the shell finds for that one is no longer written.
            self.current_look = Some(look);
            return Asked::Look { look, text, looking: looking(look), live: None };
        }
        if said.starts_with("open ") || said.starts_with("trip ") {
            while self.opened.front().is_some_and(|t| now_ms.saturating_sub(*t) >= 1000) {
                self.opened.pop_front();
            }
            if self.opened.len() >= OPENS_PER_SECOND {
                return Asked::Nothing;
            }
            self.opened.push_back(now_ms);
        }
        if let Some(o) = self.resolve_trip(said) {
            return Asked::Trip(o);
        }
        self.resolve(said).map_or(Asked::Nothing, Asked::Open)
    }

    /// The lines for what was found for look number `look`, made while `guard` was the case; `recheck` is the shell's own look at Private
    /// mode and the lock, asked once more right before anything is written, under the same hold on this host as the write.
    /// Not Open then: nothing of the trip is written and what it handed out is forgotten; Private is said as the day says it, and
    /// the lock only sends the picture home.
    pub fn reply(&mut self, look: u64, guard: Guard, recheck: &dyn Fn() -> Guard, found: &Found, path_of: &dyn Fn(Of) -> Option<std::path::PathBuf>) -> Vec<String> {
        // The person has asked for another since, or this one was never asked: nothing is written for it.
        if self.current_look != Some(look) {
            return Vec::new();
        }
        let effective = if guard == Guard::Open { recheck() } else { guard };
        match effective {
            Guard::Open => {}
            Guard::Locked => {
                self.forget();
                self.trip = None;
                return vec![RIVER.to_string()];
            }
            Guard::Private => {
                self.handed.clear();
                self.trip = None;
                if self.mode == Some(Mode::Private) {
                    return Vec::new();
                }
                self.mode = Some(Mode::Private);
                self.told_private = true;
                self.last_body.clear();
                return vec![encode(&Line { v: VERSION, say: "private".into(), ..Line::default() })];
            }
        }
        self.trip_seq += 1;
        let seq = self.trip_seq;
        let (line, opens) = match found {
            Found::Trip(t) => crate::trip::trip_line(look, seq, t, path_of),
            Found::NoDates(w) => {
                let all: Vec<yantrik_trip::Thing> = w.notes.iter().chain(&w.files).cloned().collect();
                crate::trip::nothing_line(look, seq, &w.line, &all, path_of)
            }
            Found::NotATrip => crate::trip::nothing_line(look, seq, NOT_A_TRIP, &[], path_of),
        };
        self.trip = Some((seq, opens));
        vec![line]
    }

    /// What a `trip <number> <number>` line the app wrote was for; `None` for anything the shell did not hand out.
    pub fn resolve_trip(&self, said: &str) -> Option<Opening> {
        let mut parts = said.trim_end_matches(['\n', '\r']).split(' ');
        if parts.next()? != "trip" {
            return None;
        }
        let seq: u64 = parts.next()?.parse().ok()?;
        let open: usize = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let (held, opens) = self.trip.as_ref()?;
        (*held == seq).then(|| opens.get(open).cloned()).flatten()
    }

    /// What a line the app wrote on its standard output was for. `None` for anything the shell did not hand out.
    pub fn resolve(&self, said: &str) -> Option<Origin> {
        let mut parts = said.trim_end_matches(['\n', '\r']).split(' ');
        if parts.next()? != "open" {
            return None;
        }
        let seq: u64 = parts.next()?.parse().ok()?;
        let open: u32 = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let (_, origins) = self.handed.iter().find(|(s, _)| *s == seq)?;
        origins.get(open as usize).copied().flatten()
    }
}

fn shown(built: &Built, kept: usize) -> String {
    tidy(&format!("{} Showing the {} nearest to now.", built.summary, kept), MAX_LINE_CHARS)
}

fn encode(line: &Line) -> String {
    serde_json::to_string(line).expect("a line is plain data")
}

/// The day as a line (without its day number), and where each of its knots came from, keeping the
/// [`MAX_KNOTS`] nearest to now when there are more.
fn day_line(built: &Built, openable: &dyn Fn(Origin) -> bool) -> (Line, Vec<Option<Origin>>) {
    let now = built.day.now;
    let mut keep: Vec<usize> = (0..built.day.moments.len()).collect();
    let cut = keep.len() > MAX_KNOTS;
    if cut {
        keep.sort_by(|a, b| (built.day.moments[*a].at - now).abs().total_cmp(&(built.day.moments[*b].at - now).abs()));
        keep.truncate(MAX_KNOTS);
        keep.sort_unstable();
    }
    let knots: Vec<KnotLine> = keep
        .iter()
        .enumerate()
        .map(|(n, i)| {
            let m = &built.day.moments[*i];
            KnotLine { at: m.at, kind: kind_word(m.kind).into(), waits: m.waits, line: tidy(&built.lines[*i], MAX_LINE_CHARS), name: built.notes[*i].name.clone(), end: built.notes[*i].end, carried: built.notes[*i].carried, more: built.notes[*i].more.clone(), open: n as u32, openable: openable(built.origins[*i]) }
        })
        .collect();
    let origins = keep.iter().map(|i| openable(built.origins[*i]).then_some(built.origins[*i])).collect();
    let summary = if cut { shown(built, knots.len()) } else { tidy(&built.summary, MAX_LINE_CHARS) };
    let line = Line {
        v: VERSION,
        say: "day".into(),
        seq: None,
        now: Some(now),
        flow: Some(built.day.flow.iter().map(|f| if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 }).collect()),
        knots: Some(knots),
        unreadable: Some(built.unreadable.clone()),
        summary: Some(summary),
        ..Line::default()
    };
    (line, origins)
}
