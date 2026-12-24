//! The shell's half: when to write, what to write, and what a number the app writes back was for.

use std::collections::VecDeque;
use yantrik_river::record::{Built, Guard, Origin};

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
        Host { seq: 0, mode: None, last_body: String::new(), last_at: 0, calm: false, handed: VecDeque::new() }
    }

    /// The line to write now (without its newline), or `None`. `now` is seconds on any steady clock.
    ///
    /// Locked: nothing is written, and the next open day is written at once. Private: one line that says so, at
    /// once, and nothing else until it is off; what was handed out is forgotten. Open: the first day at once, then a
    /// changed day at most every [`EVERY_SECONDS`].
    pub fn offer(&mut self, now: u64, guard: Guard, built: &Built) -> Option<String> {
        self.offer_with(now, guard, built, &|_| true)
    }

    /// [`Host::offer`], saying which knots the shell can open the real thing behind. A number for one it cannot
    /// does nothing, as one it never handed out does nothing.
    pub fn offer_with(&mut self, now: u64, guard: Guard, built: &Built, openable: &dyn Fn(Origin) -> bool) -> Option<String> {
        match guard {
            Guard::Locked => {
                self.forget();
                None
            }
            Guard::Private => {
                self.handed.clear();
                if self.mode == Some(Mode::Private) {
                    return None;
                }
                self.mode = Some(Mode::Private);
                self.last_body.clear();
                Some(encode(&Line { v: VERSION, say: "private".into(), ..Line::default() }))
            }
            Guard::Open => {
                let (mut line, mut origins) = day_line(built, openable);
                line.calm = self.calm.then_some(true);
                let body = encode(&line);
                if self.mode == Some(Mode::Open) && (body == self.last_body || now.saturating_sub(self.last_at) < EVERY_SECONDS) {
                    return None;
                }
                self.seq += 1;
                line.seq = Some(self.seq);
                let mut text = encode(&line);
                // Over the bound: the farthest knots go first.
                while text.len() > MAX_LINE {
                    let knots = line.knots.as_mut().expect("a day has knots");
                    if knots.is_empty() {
                        return None;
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
                Some(text)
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
    format!("{} Showing the {} nearest to now.", built.summary, kept)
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
            KnotLine { at: m.at, kind: kind_word(m.kind).into(), waits: m.waits, line: built.lines[*i].clone(), open: n as u32, openable: openable(built.origins[*i]) }
        })
        .collect();
    let origins = keep.iter().map(|i| openable(built.origins[*i]).then_some(built.origins[*i])).collect();
    let summary = if cut { shown(built, knots.len()) } else { built.summary.clone() };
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
