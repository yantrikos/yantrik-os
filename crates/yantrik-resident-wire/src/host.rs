//! The shell's half: when to write, what to write, and what a number the app writes back was for.

use std::collections::VecDeque;
use yantrik_river::record::{tidy, Built, Guard, Origin, MAX_LINE_CHARS};

use crate::wire::{kind_word, KnotLine, Line};
use crate::{EVERY_SECONDS, MAX_KNOTS, MAX_LINE, VERSION};

/// What the app writes on its standard output to open the real thing behind a knot.
pub struct Handed;

impl Handed {
    /// `open <day> <knot>` and a newline: the day's number and the number the shell gave that knot.
    pub fn line(seq: u64, open: u32) -> String {
        format!("open {seq} {open}\n")
    }
}

/// What the app writes back is bounded too: a line is at most this many characters, and at most [`OUT_PER_SECOND`] lines
/// go out in a second; more are dropped, not queued.
pub const OUT_LINE_CHARS: usize = 200;
pub const OUT_PER_SECOND: usize = 5;

/// The app's side of that bound.
#[derive(Default)]
pub struct Outbox {
    sent: VecDeque<u64>,
}

impl Outbox {
    pub fn new() -> Outbox {
        Outbox::default()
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
}

impl Default for Host {
    fn default() -> Self {
        Host::new()
    }
}

impl Host {
    pub fn new() -> Host {
        Host { seq: 0, mode: None, last_body: String::new(), last_at: 0, calm: false, told_private: false, handed: VecDeque::new() }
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
                Vec::new()
            }
            Guard::Private => {
                self.handed.clear();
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
        calm: None,
    };
    (line, origins)
}
