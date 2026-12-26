//! Asking for a trip (#1985, part 2): the line at the bottom, the look, the wait for the answer, the flight to the trip and the
//! way back, and opening what the trip is made of. Every rule here is tested without Slint (`ask_tests.rs`).

use super::*;

impl Model {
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
        } else if self.on_a_trip() {
            "Esc for today".into()
        } else if live {
            "Type to plan a trip · Esc for the desktop".into()
        } else {
            "Esc for the desktop".into()
        }
    }

    /// A key while the line is open: g, t, b, Home and the arrows are the line's, and nothing else is.
    pub(super) fn key_in_line(&mut self, name: &str) -> Keyed {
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
    pub(super) fn look(&mut self) {
        let Some(e) = self.typing.as_ref() else { return };
        let text = e.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let ms = self.now_ms();
        match self.out.look(&text, ms) {
            Some((look, line)) => {
                (self.said)(line);
                self.typing = None;
                self.found = None;
                // A new look replaces the one before it: what comes back for that one is dropped.
                self.looking = Some(Looking { look, since: 0.0, answer: None, sent: false });
                self.asked = Some(Ask::Go(Scene::gathering()));
                self.follows = true;
            }
            None => self.notice = "One moment, then Enter again.".to_string(),
        }
    }

    /// The shell says a trip was said somewhere else (#1985): the light lets go at once, for look number `look`, which the shell is
    /// already finding. Nothing is typed twice and nothing is asked of the shell. A window that has drawn nothing yet starts at
    /// the window's edges and comes in as one movement, so that it never shows today's river first.
    pub(super) fn sent_to_a_trip(&mut self, look: u64) {
        let first = self.pixels.is_empty() && self.river.is_none() && !self.stage.moving() && self.trip.is_none();
        if first {
            self.stage = Stage::new(Scene::edges());
            self.stage.set_reduce_motion(self.reduce_motion);
        }
        self.typing = None;
        self.found = None;
        self.selected = None;
        self.follows = true;
        self.looking = Some(Looking { look, since: 0.0, answer: None, sent: true });
        self.asked = Some(Ask::Go(Scene::gathering()));
    }

    /// The shell answered look number `look`: it is taken when it has been 1.2 s, and not before, and only for the look the
    /// person is waiting for. An answer with another number is for one they have left (Esc, and another asked).
    pub(super) fn answered(&mut self, look: u64, answer: Answer) {
        if let Some(l) = self.looking.as_mut() {
            if l.look == look && l.answer.is_none() {
                l.answer = Some(answer);
            }
        }
    }

    /// Flow back to today: the eye comes home to now.
    pub(super) fn go_home(&mut self) {
        self.follows = true;
        self.selected = None;
        self.found = None;
        self.eye_at = self.frame.as_ref().map_or(self.day.now, |f| f.day.now);
        self.asked = Some(Ask::Go(Scene::river()));
        self.touch();
    }

    /// The answer is here and it has been long enough: fly to the trip, or flow home and say why not.
    pub(super) fn land(&mut self) {
        let Some(answer) = self.looking.take().and_then(|l| l.answer) else { return };
        match answer {
            Answer::Trip(shown) => {
                let (days, things) = shown.for_picture();
                let trip = Trip::new(days, things.into_iter().map(|(at, note)| Thing { at, note }).collect());
                let names = TripNames {
                    places: shown.places.iter().map(|p| (p.name.clone(), p.dates.clone())).collect(),
                    more: shown.places.iter().map(|p| p.more as usize).collect(),
                    things: shown.things.iter().map(|t| t.name.clone()).collect(),
                };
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
    pub(super) fn open_number(&mut self, seq: u64, open: u32) {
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
    pub(super) fn open_near(&mut self) {
        let Some(v) = &self.trip else { return };
        let along = self.eye_at / 1439.0;
        // The lantern is where the picture has put it (a little aside when several hang at one place), not where it was first asked.
        let at = |k: usize| if k < v.trip.things() { v.trip.lamp_at(k) } else { v.shown.things[k].moment };
        let lamp = (0..v.shown.things.len()).filter(|k| (at(*k) - along).abs() <= 0.08).min_by(|a, b| (at(*a) - along).abs().total_cmp(&(at(*b) - along).abs()));
        let (seq, open) = match lamp {
            Some(k) => (v.shown.seq, v.shown.things[k].open),
            None => match v.trip.nearest(along).and_then(|p| v.shown.places.get(p)) {
                Some(p) => (v.shown.seq, p.open),
                None => return,
            },
        };
        self.open_number(seq, open);
    }

    /// A click on a lantern (or a city) of the trip opens it.
    pub(super) fn click_on_trip(&mut self, x: f32, y: f32) {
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

    pub(super) fn now_ms(&self) -> u64 {
        self.clock.as_ref().map_or_else(|| self.began.elapsed().as_millis() as u64, |c| c())
    }

    /// For tests: the clock the one-a-second rules read.
    pub fn set_clock(&mut self, clock: Arc<dyn Fn() -> u64 + Send + Sync>) {
        self.clock = Some(clock);
    }

    /// A look waits: for the answer, at least [`LOOK_AT_LEAST`] seconds, and at most [`LOOK_AT_MOST`].
    pub(super) fn wait(&mut self, dt: f32) {
        let Some(l) = self.looking.as_mut() else { return };
        l.since += dt;
        // A look the person typed waits 1.2 s, so that the eye can follow the light letting go; one the shell sent has no such wait.
        let least = if l.sent { 0.0 } else { LOOK_AT_LEAST };
        if l.since >= least && l.answer.is_some() {
            self.land();
        } else if l.since >= LOOK_AT_MOST {
            self.looking = None;
            self.notice = String::new();
            self.found = Some(NothingShown { look: 0, seq: 0, line: "The desktop did not answer.".into(), things: Vec::new() });
            self.follows = true;
            self.asked = Some(Ask::Go(Scene::river()));
        }
    }
}
