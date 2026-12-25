//! What Resident knows and does, with no window: the day it was given, where the eye is, what is chosen, how fast it
//! moves. Every rule here is tested without Slint (`model_tests.rs`).
//!
//! Nothing here reads a record. The day is whatever the shell wrote into the standard input (`yantrik-resident-wire`);
//! until it has written one there is no light.

use std::sync::Arc;
use std::time::Instant;

use yantrik_resident_wire::host::{Handed, Outbox};
use yantrik_resident_wire::reader::{Dropped, Frame, Heard};
use yantrik_resident_wire::trip::{NothingShown, TripShown};
use yantrik_river::record::unread_of;
use yantrik_river::words::{eye_sentence, Seen};
use yantrik_river::{Day, Eye, River, Scene, Stage, Thing, Trip};

use crate::labels::{labels, trip_labels, Label, TripNames};
pub use crate::pace::{pace_for, Pace};

/// Where the day comes from, as far as the app can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Started with no pipe on its standard input (by a mind, from a terminal): it shows nothing.
    NoPipe,
    /// The pipe is there; the shell has not written yet.
    Waiting,
    Live,
    /// The shell said Private mode is on.
    Private,
    /// The shell closed the pipe: the last picture stays.
    Closed,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyed {
    /// Escape: back to the desktop, at once.
    Leave,
    Handled,
    Ignored,
}

pub struct Words {
    pub time: String,
    pub sentence: String,
    /// The eye is at now: the clock is gold.
    pub at_now: bool,
}

/// The line at the bottom is at most this many characters (what the shell takes in a look).
pub const LINE_CHARS: usize = 200;
/// The answer is never taken before this long after Enter, so that the eye can follow the light letting go.
pub const LOOK_AT_LEAST: f32 = 1.2;
/// No answer for this long: it is said, and the light flows home.
pub const LOOK_AT_MOST: f32 = 25.0;

/// The line being typed, and where its cursor is (in characters).
#[derive(Clone, Debug, Default)]
struct Entry {
    text: String,
    cursor: usize,
}

/// A look the shell has been asked for: how long ago, and what came back.
struct Looking {
    since: f32,
    answer: Option<Answer>,
}

enum Answer {
    Trip(TripShown),
    Nothing(NothingShown),
}

/// A trip as the picture and the names have it, with what the shell said (for the numbers to open).
struct TripView {
    shown: TripShown,
    trip: Trip,
    names: TripNames,
}

/// A change of shape the person asked for.
#[derive(Clone, Debug)]
enum Ask {
    Go(Scene),
}

/// The size it draws at: the window's, never more than 1280 by 800, the same shape, never empty.
pub fn draw_size(w: usize, h: usize) -> (usize, usize) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let scale = (1280.0 / w).min(800.0 / h).min(1.0);
    (((w * scale).round() as usize).max(16), ((h * scale).round() as usize).max(16))
}

/// One grain of light for about every 51 pixels: 20 000 at 1280 by 800, fewer for a smaller window.
pub fn grains_for(size: (usize, usize)) -> usize {
    (size.0 * size.1 / 51).clamp(500, 20_000)
}

/// How many grains of light to draw: fewer by itself when the machine is slower than the budget.
pub struct Grains {
    now: usize,
    took: Vec<f32>,
}

impl Grains {
    /// A frame may take this long: under 60% of a core at 24 pictures a second.
    pub const BUDGET_MS: f32 = 1000.0 / 24.0 * 0.6;
    pub const LEAST: usize = 8_000;
    const WINDOW: usize = 12;

    pub fn new(n: usize) -> Grains {
        Grains { now: n, took: Vec::new() }
    }

    pub fn now(&self) -> usize {
        self.now
    }

    /// One drawing took `ms`. The new number of grains when twelve in a row (their median) were over the budget.
    pub fn after_draw(&mut self, ms: f32) -> Option<usize> {
        self.took.push(ms);
        if self.took.len() < Self::WINDOW {
            return None;
        }
        let mut s = std::mem::take(&mut self.took);
        s.sort_by(f32::total_cmp);
        if s[s.len() / 2] <= Self::BUDGET_MS || self.now <= Self::LEAST {
            return None;
        }
        self.now = (self.now * 3 / 4).max(Self::LEAST);
        Some(self.now)
    }
}

type Say = Arc<dyn Fn(String) + Send + Sync>;

pub struct Model {
    link: Link,
    frame: Option<Frame>,
    day: Day,
    eye_at: f32,
    /// The eye rests on now and goes with it, until the person moves it; Home brings it back.
    follows: bool,
    distance: f32,
    selected: Option<usize>,
    reduce_motion: bool,
    /// The window has the keyboard, in whichever part. The window says it as one word: Tab from one part to another is
    /// not "covered".
    focused: bool,
    /// The shell said Private mode is on and has not said it is over: no day is taken.
    awaiting_live: bool,
    /// The app's own signal says Private mode is on (the framework's word): no day is taken, whatever the shell says.
    own_private: bool,
    /// The shell closed the pipe: nobody will write again, so nothing is waited for.
    pipe_closed: bool,
    out: Outbox,
    began: Instant,
    /// Milliseconds on a steady clock; tests hand in their own.
    clock: Option<Arc<dyn Fn() -> u64 + Send + Sync>>,
    idle: f32,
    /// Seconds since the person last moved the eye.
    since_travel: f32,
    seconds: f32,
    dirty: bool,
    notice: String,
    press: Option<(f32, f32, bool)>,
    size: (usize, usize),
    grains: Grains,
    river: Option<(River, (usize, usize), usize)>,
    stage: Stage,
    /// The trip the shell found for what was typed. It is the person's and goes with the day: Private mode and the lock clear it.
    trip: Option<TripView>,
    /// The line at the bottom, while it is open.
    typing: Option<Entry>,
    /// A look in flight.
    looking: Option<Looking>,
    /// What was found instead of a trip: a sentence and the notes and files to open.
    found: Option<NothingShown>,
    /// A change asked for, made at the next picture, when there is a river to take the grains from.
    asked: Option<Ask>,
    /// How many pictures have been drawn: each change of shape is its own flight.
    changes: u32,
    pixels: Vec<u8>,
    said: Say,
    pub(crate) last_tick: Option<Instant>,
    pub(crate) armed: Option<Pace>,
}

const REACH_MINUTES: f32 = 20.0;
/// How much further a step goes on a trip: the eye's range is the whole way, 1440 in all.
const TRIP_STEP: f32 = 2.4;

impl Model {
    /// The distance of the eye from the river: far, and close to a chosen knot.
    pub const FAR: f32 = 4.6;
    pub const CLOSE: f32 = 3.2;

    pub fn new(link: Link, said: Say) -> Model {
        Model {
            link,
            frame: None,
            day: Day { now: 0.0, flow: [0.0; 96], moments: Vec::new() },
            eye_at: 0.0,
            follows: true,
            distance: Self::FAR,
            selected: None,
            reduce_motion: false,
            focused: true,
            awaiting_live: false,
            own_private: false,
            pipe_closed: false,
            out: Outbox::new(),
            began: Instant::now(),
            clock: None,
            idle: 0.0,
            since_travel: f32::MAX,
            seconds: 4.0,
            dirty: true,
            notice: String::new(),
            press: None,
            size: (1280, 800),
            grains: Grains::new(20_000),
            river: None,
            stage: Stage::new(Scene::river()),
            trip: None,
            typing: None,
            looking: None,
            found: None,
            asked: None,
            changes: 0,
            pixels: Vec::new(),
            said,
            last_tick: None,
            armed: None,
        }
    }

    pub fn link(&self) -> Link {
        self.link
    }
    pub fn set_link(&mut self, link: Link) {
        self.link = link;
        self.dirty = true;
    }
    pub fn day(&self) -> &Day {
        &self.day
    }
    pub fn eye_at(&self) -> f32 {
        self.eye_at
    }
    pub fn eye(&self) -> Eye {
        Eye { distance: self.distance, ..Eye::on(self.eye_at) }
    }
    pub fn eye_to(&mut self, at: f32) {
        self.eye_at = at.clamp(0.0, 1439.0);
        self.dirty = true;
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn seconds(&self) -> f32 {
        self.seconds
    }
    pub fn notice(&self) -> &str {
        &self.notice
    }
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    pub fn picture_size(&self) -> (usize, usize) {
        draw_size(self.size.0, self.size.1)
    }
    pub fn grains(&self) -> usize {
        self.grains.now()
    }
    pub fn target_distance(&self) -> f32 {
        if self.selected.is_some() { Self::CLOSE } else { Self::FAR }
    }
    pub fn draws_a_river(&self) -> bool {
        self.link != Link::NoPipe
    }
    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// The shape the light has, or is changing to.
    pub fn scene(&self) -> &Scene {
        self.stage.scene()
    }

    /// The light is changing shape.
    pub fn flying(&self) -> bool {
        self.stage.moving() || self.asked.is_some()
    }

    fn reset_scene(&mut self) {
        self.trip = None;
        self.typing = None;
        self.looking = None;
        self.found = None;
        self.stage = Stage::new(Scene::river());
        self.stage.set_reduce_motion(self.reduce_motion);
        self.asked = None;
    }

    /// The light is, or is becoming, a trip.
    fn on_a_trip(&self) -> bool {
        self.trip.is_some() && self.stage.scene().land() > 0.0
    }

    pub fn typing(&self) -> bool {
        self.typing.is_some()
    }

    /// A look is in flight: the light is waiting for the answer.
    pub fn looking(&self) -> bool {
        self.looking.is_some()
    }

    /// The line as it stands: what is before the cursor and what is after it.
    pub fn entry(&self) -> (String, String) {
        self.typing.as_ref().map_or((String::new(), String::new()), |e| {
            let at = e.text.char_indices().nth(e.cursor).map_or(e.text.len(), |(i, _)| i);
            (e.text[..at].to_string(), e.text[at..].to_string())
        })
    }

    /// What the line says before anything is typed.
    pub fn prompt(&self) -> &'static str {
        "What are you planning?"
    }

    /// The one hint at the corner: each thing it says is true now.
    pub fn hint(&self) -> String {
        let live = self.link == Link::Live;
        if self.typing.is_some() {
            "Enter to look · Esc to close the line".into()
        } else if self.looking.is_some() {
            "Looking · Esc to stop".into()
        } else if self.on_a_trip() && live {
            "Enter to open · Esc for today · type to ask again".into()
        } else if live {
            "Type to plan a trip · Esc for the desktop".into()
        } else {
            "Esc for the desktop".into()
        }
    }

    fn touch(&mut self) {
        self.idle = 0.0;
        self.dirty = true;
    }

    // ── what the shell said ──

    pub fn heard(&mut self, h: Heard) {
        match h {
            Heard::Day(_) if self.awaiting_live || self.own_private => self.notice = Dropped::AfterPrivate.words().to_string(),
            Heard::Live => {
                self.awaiting_live = false;
                if self.link == Link::Private && !self.own_private {
                    self.link = self.after_private();
                }
            }
            Heard::Day(f) => {
                if self.frame.is_none() || self.follows {
                    self.eye_at = f.day.now;
                }
                self.notice = f.unreadable.join(" ");
                self.set_reduce_motion(f.reduce_motion);
                let chosen = self.selected;
                self.selected = chosen.and_then(|i| self.same_knot(i, &f));
                if chosen.is_some() && self.selected.is_none() {
                    // The knot is no longer in the day: the eye does not stay at its time, with nothing there.
                    self.follows = true;
                    self.eye_at = f.day.now;
                }
                self.day = f.day.clone();
                self.frame = Some(f);
                self.link = Link::Live;
            }
            Heard::Private => {
                self.hide();
                self.awaiting_live = true;
            }
            Heard::Looking => {}
            Heard::Trip(_) | Heard::Nothing(_) if self.awaiting_live || self.own_private => {}
            Heard::Trip(t) => self.answered(Answer::Trip(t)),
            Heard::Nothing(n) => self.answered(Answer::Nothing(n)),
            // The shell put the trip away (the lock): the picture goes home, and what was waiting for is not waited for.
            Heard::River => {
                self.looking = None;
                self.typing = None;
                self.found = None;
                if self.trip.is_some() || !self.stage.scene().is_river() {
                    self.go_home();
                }
            }
            Heard::Dropped(why) => self.notice = why.words().to_string(),
            Heard::Closed => {
                self.pipe_closed = true;
                self.link = if self.link == Link::Private { Link::Private } else { Link::Closed };
            }
        }
        self.dirty = true;
    }

    /// Where the chosen knot is in a new day: a knot added before it must not put another under the Open button.
    fn same_knot(&self, i: usize, new: &Frame) -> Option<usize> {
        let old = self.day.moments.get(i)?;
        let (name, line) = (self.frame.as_ref()?.names.get(i)?, self.frame.as_ref()?.lines.get(i)?);
        let same: Vec<usize> = (0..new.day.moments.len())
            .filter(|j| new.day.moments[*j].at == old.at && new.day.moments[*j].kind == old.kind && new.names.get(*j) == Some(name))
            .collect();
        // Its line may have changed ("not yet due" is now "still waiting"), but two of one name are told apart by it.
        same.iter().copied().find(|j| new.lines.get(*j) == Some(line)).or(match same.as_slice() {
            [one] => Some(*one),
            _ => None,
        })
    }

    /// The app's own signal that Private mode began (`true`) or ended. While it is on no day is taken. When it ends and the
    /// shell never said Private (it looks only every few seconds), the app falls back to its own signal: it waits for the day
    /// and does not stay on "Private mode is on". When the shell did say it, the shell's `live` ends it.
    pub fn privacy(&mut self, on: bool) {
        self.own_private = on;
        if on {
            self.hide();
        } else if self.link == Link::Private && !self.awaiting_live {
            self.link = self.after_private();
            self.dirty = true;
        }
    }

    /// Where Private mode leaves the app: waiting for a day, or, when nobody will write again, closed.
    fn after_private(&self) -> Link {
        if self.pipe_closed { Link::Closed } else { Link::Waiting }
    }

    /// Nothing of the person is kept: not the day, not a chosen knot, not a sentence.
    pub fn hide(&mut self) {
        let now = self.day.now;
        self.frame = None;
        self.day = Day { now, flow: [0.0; 96], moments: Vec::new() };
        self.selected = None;
        self.follows = true;
        self.eye_at = now;
        self.notice.clear();
        self.reset_scene();
        self.link = Link::Private;
        self.dirty = true;
    }

    // ── the person ──

    pub fn key(&mut self, name: &str, shift: bool) -> Keyed {
        // A key only comes to a window that has the keyboard.
        self.focused = true;
        if self.typing.is_some() {
            return self.key_in_line(name);
        }
        let step = if shift { 60.0 } else { 15.0 };
        match name {
            "escape" => {
                if self.looking.is_some() {
                    // Stop: the light flows home and the answer, when it comes, is not wanted.
                    self.looking = None;
                    self.go_home();
                } else if self.on_a_trip() {
                    self.go_home();
                } else {
                    return Keyed::Leave;
                }
            }
            "left" => self.travel(-step),
            "right" => self.travel(step),
            "home" => self.home(),
            "backspace" if self.on_a_trip() => self.go_home(),
            "enter" => self.enter(),
            _ => return Keyed::Ignored,
        }
        Keyed::Handled
    }

    /// A key while the line is open: g, t, b, Home and the arrows are the line's, and nothing else is.
    fn key_in_line(&mut self, name: &str) -> Keyed {
        let Some(e) = self.typing.as_mut() else { return Keyed::Ignored };
        let len = e.text.chars().count();
        match name {
            "escape" => self.typing = None,
            "enter" => self.look(),
            "left" => e.cursor = e.cursor.saturating_sub(1),
            "right" => e.cursor = (e.cursor + 1).min(len),
            "home" => e.cursor = 0,
            "end" => e.cursor = len,
            "up" | "down" => {}
            "backspace" if len == 0 => {
                self.typing = None;
                if self.on_a_trip() {
                    self.go_home();
                }
            }
            "backspace" if e.cursor > 0 => {
                let at = e.text.char_indices().nth(e.cursor - 1).map_or(0, |(i, _)| i);
                e.text.remove(at);
                e.cursor -= 1;
            }
            "delete" if e.cursor < len => {
                let at = e.text.char_indices().nth(e.cursor).map_or(0, |(i, _)| i);
                e.text.remove(at);
            }
            "backspace" | "delete" => {}
            _ => return Keyed::Ignored,
        }
        self.touch();
        Keyed::Handled
    }

    /// What the person typed: a letter or a slash opens the line; in the line anything that prints goes in.
    pub fn text(&mut self, typed: &str) -> Keyed {
        self.focused = true;
        let printable = |c: char| !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c);
        let chars: Vec<char> = typed.chars().filter(|c| printable(*c)).collect();
        if chars.is_empty() || chars.len() != typed.chars().count() {
            return Keyed::Ignored;
        }
        if self.typing.is_none() {
            let first = chars[0];
            if self.link != Link::Live || self.looking.is_some() || !(first.is_alphabetic() || first == '/') {
                return Keyed::Ignored;
            }
            self.typing = Some(Entry::default());
            self.found = None;
            if first == '/' {
                self.touch();
                return Keyed::Handled;
            }
        }
        if let Some(e) = self.typing.as_mut() {
            for c in chars {
                if e.text.chars().count() >= LINE_CHARS {
                    break;
                }
                let at = e.text.char_indices().nth(e.cursor).map_or(e.text.len(), |(i, _)| i);
                e.text.insert(at, c);
                e.cursor += 1;
            }
        }
        self.touch();
        Keyed::Handled
    }

    /// Enter in the line: ask the shell to look, at most once a second, and let the light go at once.
    fn look(&mut self) {
        let Some(e) = self.typing.as_ref() else { return };
        let text = e.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let ms = self.now_ms();
        match self.out.look(&text, ms) {
            Some(line) => {
                (self.said)(line);
                self.typing = None;
                self.found = None;
                self.looking = Some(Looking { since: 0.0, answer: None });
                self.asked = Some(Ask::Go(Scene::gathering()));
                self.follows = true;
            }
            None => self.notice = "One moment, then Enter again.".to_string(),
        }
    }

    /// The shell answered: it is taken when it has been 1.2 s, and not before.
    fn answered(&mut self, answer: Answer) {
        if let Some(l) = self.looking.as_mut() {
            if l.answer.is_none() {
                l.answer = Some(answer);
            }
        }
    }

    /// Flow back to today: the eye comes home to now.
    fn go_home(&mut self) {
        self.follows = true;
        self.selected = None;
        self.found = None;
        self.eye_at = self.frame.as_ref().map_or(self.day.now, |f| f.day.now);
        self.asked = Some(Ask::Go(Scene::river()));
        self.touch();
    }

    /// The answer is here and it has been long enough: fly to the trip, or flow home and say why not.
    fn land(&mut self) {
        let Some(answer) = self.looking.take().and_then(|l| l.answer) else { return };
        match answer {
            Answer::Trip(shown) => {
                let (days, things) = shown.for_picture();
                let trip = Trip::new(days, things.into_iter().map(|(at, note)| Thing { at, note }).collect());
                let names = TripNames { places: shown.places.iter().map(|p| (p.name.clone(), p.dates.clone())).collect(), things: shown.things.iter().map(|t| t.name.clone()).collect() };
                self.follows = false;
                self.selected = None;
                self.eye_at = 0.0;
                self.asked = Some(Ask::Go(Scene::trip(trip.clone())));
                self.trip = Some(TripView { shown, trip, names });
            }
            Answer::Nothing(n) => {
                self.found = Some(n);
                self.trip = None;
                self.follows = true;
                self.eye_at = self.frame.as_ref().map_or(self.day.now, |f| f.day.now);
                self.asked = Some(Ask::Go(Scene::river()));
            }
        }
        self.touch();
    }

    /// Open a row of the trip or of what was found, by the number the shell gave it: it asks the shell, and nothing else.
    fn open_number(&mut self, seq: u64, open: u32) {
        let ms = self.now_ms();
        if let Some(line) = self.out.send(Handed::trip_line(seq, open), ms) {
            (self.said)(line);
        }
    }

    /// A row of the list: in a trip or in what was found it opens that row; in the day it comes closer to the knot.
    pub fn choose(&mut self, i: usize) {
        self.touch();
        if let Some(v) = &self.trip {
            if self.on_a_trip() {
                let opens: Vec<u32> = v.shown.places.iter().map(|p| p.open).chain(v.shown.things.iter().map(|t| t.open)).collect();
                if let Some(open) = opens.get(i).copied() {
                    let seq = v.shown.seq;
                    self.open_number(seq, open);
                }
                return;
            }
        }
        if let Some(n) = &self.found {
            if let Some(t) = n.things.get(i) {
                let (seq, open) = (n.seq, t.open);
                self.open_number(seq, open);
            }
            return;
        }
        self.select(i);
    }

    /// Enter on a trip: the lantern nearest the eye, or the place under it.
    fn open_near(&mut self) {
        let Some(v) = &self.trip else { return };
        let along = self.eye_at / 1439.0;
        let lamp = v.shown.things.iter().filter(|t| (t.moment - along).abs() <= 0.08).min_by(|a, b| (a.moment - along).abs().total_cmp(&(b.moment - along).abs()));
        let (seq, open) = match lamp {
            Some(t) => (v.shown.seq, t.open),
            None => match v.trip.nearest(along).and_then(|p| v.shown.places.get(p)) {
                Some(p) => (v.shown.seq, p.open),
                None => return,
            },
        };
        self.open_number(seq, open);
    }

    fn travel(&mut self, minutes: f32) {
        // The clock and the sentence are about where the eye is, not about a knot it has left.
        self.selected = None;
        self.follows = false;
        self.settle();
        // On a trip the eye goes along the way: the same keys and wheel, with larger steps.
        let minutes = if self.on_a_trip() { minutes * TRIP_STEP } else { minutes };
        self.eye_at = (self.eye_at + minutes).clamp(0.0, 1439.0);
        self.since_travel = 0.0;
        self.touch();
    }

    pub fn wheel(&mut self, delta: f32) {
        self.travel(-delta * 0.75);
    }

    pub fn home(&mut self) {
        self.selected = None;
        self.since_travel = 0.0;
        if self.on_a_trip() {
            // Home on a trip is today.
            self.go_home();
            return;
        }
        self.found = None;
        self.follows = true;
        self.eye_at = self.frame.as_ref().map_or(self.day.now, |f| f.day.now);
        self.touch();
        self.settle();
    }

    fn enter(&mut self) {
        self.touch();
        if self.link != Link::Live {
            return;
        }
        if self.on_a_trip() {
            self.open_near();
            return;
        }
        if let Some(i) = self.nearest(self.eye_at) {
            self.select(i);
        }
    }

    pub(crate) fn nearest(&self, at: f32) -> Option<usize> {
        self.day
            .moments
            .iter()
            .enumerate()
            .map(|(i, m)| (i, (m.at - at).abs()))
            .filter(|(_, d)| *d <= REACH_MINUTES)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Come closer to a knot. A place that is not in the list does nothing.
    pub fn select(&mut self, i: usize) {
        self.touch();
        if !matches!(self.link, Link::Live | Link::Closed) || i >= self.day.moments.len() {
            return;
        }
        self.selected = Some(i);
        self.follows = false;
        self.since_travel = 0.0;
        self.eye_at = self.day.moments[i].at;
        self.settle();
    }

    fn settle(&mut self) {
        if self.reduce_motion {
            self.distance = self.target_distance();
        }
    }

    pub fn press(&mut self, x: f32, y: f32) {
        self.press = Some((x, y, false));
        self.touch();
    }

    /// Screen pixels to minutes of the day, at the eye: how far the river runs across the picture there.
    fn minutes_per_pixel(&self) -> f32 {
        let (w, h) = self.picture_size();
        let (a, _, _) = yantrik_river::project(w, h, self.eye(), self.eye_at - 30.0);
        let (b, _, _) = yantrik_river::project(w, h, self.eye(), self.eye_at + 30.0);
        let per_minute = (b - a) / 60.0;
        if per_minute.abs() < 0.01 { 0.5 } else { 1.0 / per_minute }
    }

    pub fn moved(&mut self, x: f32, y: f32) {
        let Some((px, py, dragged)) = self.press else { return };
        if dragged || (x - px).hypot(y - py) > 6.0 {
            // The day follows the hand: drag left, and the eye goes later. Only the step since the last move counts.
            self.press = Some((x, y, true));
            let minutes = (x - px) * self.minutes_per_pixel();
            self.travel(-minutes);
        }
        self.touch();
    }

    pub fn release(&mut self, x: f32, y: f32) {
        let Some((_, _, dragged)) = self.press.take() else { return };
        self.touch();
        if dragged {
            return;
        }
        let (w, h) = self.picture_size();
        if self.on_a_trip() {
            self.click_on_trip(x, y);
            return;
        }
        let hit = if self.link == Link::Live { yantrik_river::knot_at(&self.day, w, h, self.eye(), x, y) } else { None };
        match hit {
            Some(i) => self.select(i),
            None => {
                self.selected = None;
                self.settle();
            }
        }
    }

    /// A click on a lantern (or a city) of the trip opens it.
    fn click_on_trip(&mut self, x: f32, y: f32) {
        let Some(v) = &self.trip else { return };
        let (w, h) = self.picture_size();
        // Clicks are in the window's pixels; the picture may be smaller.
        let (x, y) = (x * w as f32 / self.size.0.max(1) as f32, y * h as f32 / self.size.1.max(1) as f32);
        let looks = v.trip.looks(w, h, self.eye(), self.seconds);
        let hit = |s: &yantrik_river::trip::Spot| (s.x - x).hypot(s.y - y) <= (s.size * 1.6).max(14.0);
        let pick = looks.lamps.iter().position(hit).and_then(|k| v.shown.things.get(k)).map(|t| t.open).or_else(|| looks.cities.iter().position(hit).and_then(|k| v.shown.places.get(k)).map(|p| p.open));
        if let Some(open) = pick {
            let seq = v.shown.seq;
            self.open_number(seq, open);
        }
    }

    pub fn can_open(&self) -> bool {
        self.link == Link::Live
            && self.selected.is_some_and(|i| self.frame.as_ref().and_then(|f| f.openable.get(i)).copied().unwrap_or(false))
    }

    /// The button: ask the shell, on the standard output, to open the real thing behind the chosen knot.
    pub fn open(&mut self) {
        self.touch();
        if !self.can_open() {
            return;
        }
        if let (Some(f), Some(i)) = (&self.frame, self.selected) {
            if let Some(open) = f.opens.get(i) {
                // At most 200 characters a line and five lines a second; more are dropped.
                let ms = self.began.elapsed().as_millis() as u64;
                if let Some(line) = self.out.send(Handed::line(f.seq, *open), ms) {
                    (self.said)(line);
                }
            }
        }
    }

    pub fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
        self.stage.set_reduce_motion(on);
        self.settle();
        self.dirty = true;
    }

    /// The window gained (`true`) or lost the keyboard: covered is not having it.
    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        self.dirty = true;
    }

    /// The row the list starts at when the keyboard comes to it: the chosen one, else the first that is not behind the eye.
    pub fn list_start(&self) -> usize {
        let last = self.day.moments.len().saturating_sub(1);
        self.selected.unwrap_or_else(|| self.day.moments.iter().position(|m| m.at >= self.eye_at).unwrap_or(last))
    }

    pub fn set_size(&mut self, w: usize, h: usize) {
        if self.size != (w, h) {
            self.size = (w, h);
            self.dirty = true;
        }
    }

    // ── time ──

    pub fn idle_for(&mut self, seconds: f32) {
        self.idle += seconds;
        self.since_travel += seconds;
    }

    /// The person is travelling (a step a moment ago), or a knot is coming closer.
    fn moving(&self) -> bool {
        self.since_travel < crate::pace::TRAVEL_HOLD || (self.target_distance() - self.distance).abs() > 0.002
    }

    pub fn pace(&self) -> Pace {
        if !self.draws_a_river() || !self.focused || matches!(self.link, Link::Closed | Link::Waiting) {
            return Pace::Still;
        }
        // A change of shape is drawn 24 a second even for Reduce motion, whose whole change is 200 ms long.
        if (self.flying() || self.looking.is_some()) && self.link == Link::Live {
            return Pace::Moving;
        }
        if self.reduce_motion {
            return Pace::Still;
        }
        pace_for(self.moving(), self.idle)
    }

    /// Time passes for `dt` seconds: the flow runs (unless Reduce motion is on) and the eye comes closer.
    pub fn advance(&mut self, dt: f32) {
        self.idle += dt;
        self.since_travel += dt;
        self.stage.advance(dt);
        self.wait(dt);
        if !self.reduce_motion {
            self.seconds += dt;
        }
        if self.reduce_motion {
            self.distance = self.target_distance();
        } else {
            let to = self.target_distance();
            self.distance += (to - self.distance) * (1.0 - (-dt * 6.0).exp());
            if (to - self.distance).abs() < 0.002 {
                self.distance = to;
            }
        }
        self.dirty = true;
    }

    fn now_ms(&self) -> u64 {
        self.clock.as_ref().map_or_else(|| self.began.elapsed().as_millis() as u64, |c| c())
    }

    /// For tests: the clock the one-a-second rules read.
    pub fn set_clock(&mut self, clock: Arc<dyn Fn() -> u64 + Send + Sync>) {
        self.clock = Some(clock);
    }

    /// A look waits: for the answer, at least [`LOOK_AT_LEAST`] seconds, and at most [`LOOK_AT_MOST`].
    fn wait(&mut self, dt: f32) {
        let Some(l) = self.looking.as_mut() else { return };
        l.since += dt;
        if l.since >= LOOK_AT_LEAST && l.answer.is_some() {
            self.land();
        } else if l.since >= LOOK_AT_MOST {
            self.looking = None;
            self.notice = String::new();
            self.found = Some(NothingShown { seq: 0, line: "The desktop did not answer.".into(), things: Vec::new() });
            self.follows = true;
            self.asked = Some(Ask::Go(Scene::river()));
        }
    }

    // ── the picture ──

    /// A day or a window with no picture yet is drawn at once, not at the next tick.
    pub fn needs_first_picture(&self) -> bool {
        self.draws_a_river() && self.pixels.is_empty()
    }

    pub fn wants_draw(&self) -> bool {
        self.dirty && self.draws_a_river()
    }

    /// Draw the river for what is known now. `false` when there is nothing to draw or nothing changed while still.
    pub fn draw(&mut self) -> bool {
        if !self.draws_a_river() || (!self.dirty && self.pace() == Pace::Still) {
            return false;
        }
        let size = self.picture_size();
        let grains = self.grains.now().min(grains_for(size));
        let rebuild = match &self.river {
            Some((_, s, g)) => *s != size || *g != grains,
            None => true,
        };
        if rebuild {
            self.river = Some((River::new(size.0, size.1, grains), size, grains));
            self.pixels = vec![0; size.0 * size.1 * 4];
        }
        let started = Instant::now();
        let (river, _, _) = self.river.as_mut().expect("made above");
        let eye = Eye { distance: self.distance, ..Eye::on(self.eye_at) };
        match self.asked.take() {
            Some(Ask::Go(scene)) => river.go(&mut self.stage, scene, &self.day, eye, self.seconds, self.changes),
            None => {}
        }
        self.changes = self.changes.wrapping_add(1);
        river.draw_scene(&self.stage, &self.day, eye, self.seconds, &mut self.pixels);
        self.grains.after_draw(started.elapsed().as_secs_f32() * 1000.0);
        self.dirty = false;
        true
    }

    // ── words ──

    pub fn list(&self) -> Vec<(String, String)> {
        if self.link == Link::Live {
            if let (true, Some(v)) = (self.on_a_trip(), &self.trip) {
                let kind = |k: &str| if k == "note" { "Note" } else { "File" };
                return v.shown.places.iter().map(|p| (p.dates.clone(), p.name.clone())).chain(v.shown.things.iter().map(|t| (kind(&t.kind).to_string(), t.name.clone()))).collect();
            }
            if let Some(n) = &self.found {
                let kind = |k: &str| if k == "note" { "Note" } else { "File" };
                return n.things.iter().map(|t| (kind(&t.kind).to_string(), t.name.clone())).collect();
            }
        }
        match (&self.frame, self.link) {
            (Some(f), Link::Live | Link::Closed) => f.day.moments.iter().zip(&f.lines).map(|(m, l)| (clock(m.at), l.clone())).collect(),
            _ => Vec::new(),
        }
    }

    pub fn words(&self) -> Words {
        // On a trip: its name, large, and its sentence beside it.
        if let (true, Some(v), Link::Live) = (self.on_a_trip(), &self.trip, self.link) {
            return Words { time: v.shown.name.clone(), sentence: v.shown.sentence.clone(), at_now: false };
        }
        if self.link == Link::Live {
            if self.looking.is_some() {
                return Words { time: String::new(), sentence: "Looking.".into(), at_now: false };
            }
            if let Some(n) = &self.found {
                return Words { time: String::new(), sentence: n.line.clone(), at_now: false };
            }
        }
        let said = |time: String, sentence: &str| Words { time, sentence: sentence.to_string(), at_now: false };
        match self.link {
            Link::NoPipe => said(String::new(), "Open Resident from the launcher."),
            Link::Waiting => said(String::new(), "Waiting for the desktop to send your day."),
            Link::Private => said(String::new(), "Private mode is on. Nothing of your day is shown."),
            Link::Closed | Link::Live => {
                let Some(f) = &self.frame else {
                    return said(String::new(), "The desktop closed the connection before it sent your day.");
                };
                if self.link == Link::Closed {
                    return said(clock(self.eye_at), &format!("This is how it was at {}.", clock(f.day.now)));
                }
                let at_now = (self.eye_at - f.day.now).abs() <= yantrik_river::words::AT_NOW;
                let sentence = match self.selected {
                    // A chosen knot says its own line, and each of several by name.
                    Some(i) => match f.more.get(i).filter(|m| !m.is_empty()) {
                        Some(more) => format!("{} {more}", f.lines[i]),
                        None => f.lines[i].clone(),
                    },
                    None => self.eye_words(f),
                };
                let time = clock(if self.selected.is_some() { self.day.moments[self.selected.unwrap_or(0)].at } else { self.eye_at });
                Words { time, sentence, at_now: at_now && self.selected.is_none() }
            }
        }
    }

    /// The sentence about where the eye is; with nothing on record at all, the shell's own summary.
    fn eye_words(&self, f: &Frame) -> String {
        let seen: Vec<Seen> = f
            .day
            .moments
            .iter()
            .enumerate()
            .map(|(i, m)| Seen {
                at: m.at,
                end: f.ends.get(i).copied().flatten(),
                kind: m.kind,
                name: f.names.get(i).map_or("", String::as_str),
                line: &f.lines[i],
                carried: f.carried.get(i).copied().unwrap_or(false),
                waits: m.waits,
            })
            .collect();
        let said = eye_sentence(&seen, f.day.now, self.eye_at, unread_of(&f.unreadable));
        if said.is_empty() { f.summary.clone() } else { said }
    }

    /// The names to put on the water, for the picture as it is drawn now.
    pub fn labels(&self) -> Vec<Label> {
        // On a trip the names are put on only when the light has settled.
        if let (true, Some(v)) = (self.on_a_trip(), &self.trip) {
            let settled = !self.flying() && self.stage.scene().land() >= 1.0 && self.link == Link::Live;
            return if settled { trip_labels(&v.trip, &v.names, self.picture_size(), self.eye(), self.seconds) } else { Vec::new() };
        }
        match (&self.frame, self.link) {
            (Some(f), Link::Live) => labels(&self.day, &f.names, self.picture_size(), self.eye()),
            _ => Vec::new(),
        }
    }

    /// The hour a mind is told the eye is at: the hour only, never a minute, and none at all when a knot is in that hour
    /// (or chosen): an event's own time is the person's.
    pub fn hour_for_mind(&self) -> String {
        // Without a day there is no knot to look for, so no hour either: under Private mode it would be a chosen event's.
        if self.selected.is_some() || self.frame.is_none() || self.on_a_trip() {
            return String::new();
        }
        let hour = (self.eye_at / 60.0).floor();
        if self.day.moments.iter().any(|m| (m.at / 60.0).floor() == hour) {
            return String::new();
        }
        format!("{:02}:00", hour as u32)
    }

    /// What the screen reader says: the same words as the eye reads.
    pub fn spoken(&self) -> String {
        let w = self.words();
        if self.on_a_trip() {
            return format!("{}. {}", w.time, w.sentence);
        }
        if self.selected.is_some() { format!("{}. {}", w.time, w.sentence) } else { w.sentence }
    }
}

fn clock(m: f32) -> String {
    let t = m.clamp(0.0, 1439.0) as u32;
    format!("{:02}:{:02}", t / 60, t % 60)
}


