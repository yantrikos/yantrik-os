//! The one function that changes the model, and the timer that follows its pace.

use std::time::Duration;

use yantrik_app::effects::Effects;
use yantrik_app::timers::TimerId;
use yantrik_app::Refused;
use yantrik_resident_wire::reader::Heard;

use crate::command::Command;
use crate::model::{Keyed, Model, Pace};
use crate::Resident;

pub const TICK: TimerId = TimerId("resident.tick");
/// A Resident whose pipe has closed (the shell restarted, or switched it off) closes itself after this long.
pub const GIVE_UP: TimerId = TimerId("resident.give-up");
pub const GIVE_UP_AFTER: Duration = Duration::from_secs(60);
pub const PART_PICTURE: &str = "picture";
pub const PART_WORDS: &str = "words";
pub const PART_LIST: &str = "list";

pub fn update(m: &mut Model, command: Command, fx: &mut Effects<Resident>) -> Result<(), Refused> {
    let tick = matches!(command, Command::Tick);
    let chosen = m.selected();
    match command {
        Command::Heard(h) => {
            let day = matches!(h, Heard::Day(_) | Heard::Private | Heard::Live | Heard::Closed);
            if h == Heard::Closed {
                fx.after(GIVE_UP, GIVE_UP_AFTER, Command::GiveUp);
            }
            m.heard(h);
            if day {
                fx.changed(PART_LIST);
            }
        }
        Command::Key { name, shift } => {
            if m.key(&name, shift) == Keyed::Leave {
                // Esc: the desktop, at once. Nothing is kept, so nothing waits.
                fx.exit();
                return Ok(());
            }
            fx.changed(PART_LIST);
        }
        Command::GiveUp => {
            // Only a pipe that is still closed ends it: nothing else makes this arrive.
            if m.link() == crate::model::Link::Closed {
                fx.exit();
                return Ok(());
            }
        }
        Command::Text(typed) => {
            m.text(&typed);
            fx.changed(PART_LIST);
        }
        Command::Wheel(d) => m.wheel(d),
        Command::Press(x, y) => m.press(x, y),
        Command::Moved(x, y) => m.moved(x, y),
        Command::Released(x, y) => {
            m.release(x, y);
            fx.changed(PART_LIST);
        }
        Command::Choose(i) => {
            m.choose(i);
            fx.changed(PART_LIST);
        }
        Command::Open => m.open(),
        Command::Size(w, h) => m.set_size(w, h),
        Command::Focus(on) => m.focus(on),
        Command::Private(on) => {
            // The shell writes its own line; this only makes sure nothing waits for it.
            m.privacy(on);
            fx.changed(PART_LIST);
        }
        Command::Tick => {
            let now = fx.now();
            let dt = m.last_tick.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.5));
            m.last_tick = Some(now);
            m.advance(dt);
        }
    }
    if m.selected() != chosen {
        fx.changed(PART_LIST);
    }
    // A picture is drawn on the timer while it moves, and at once for the person's touch while it is still.
    if (tick || m.pace() == Pace::Still || m.needs_first_picture()) && m.draw() {
        fx.changed(PART_PICTURE);
    }
    fx.changed(PART_WORDS);
    follow_pace(m, fx);
    Ok(())
}

/// The timer runs only at the pace the model has: none at all when still.
fn follow_pace(m: &mut Model, fx: &mut Effects<Resident>) {
    let (pace, land) = (m.pace(), m.on_land());
    if m.armed == Some(pace) && (m.armed_land == land || pace == Pace::Still) {
        return;
    }
    match m.period_ms() {
        Some(ms) => {
            fx.every(TICK, Duration::from_millis(ms), Command::Tick);
            if m.armed.map_or(true, |p| p == Pace::Still) {
                m.last_tick = None;
            }
        }
        None => fx.stop_timer(TICK),
    }
    m.armed = Some(pace);
    m.armed_land = land;
}
