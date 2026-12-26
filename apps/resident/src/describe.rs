//! The Mind's view of Resident: that it is open and at what hour it looks. None of the lines: the day is the
//! person's, and the app was never given the records.

use yantrik_app::control::View;

use crate::model::{Link, Model};

pub fn view(m: &Model) -> View {
    let hour = m.hour_for_mind();
    let at = |what: &str| if hour.is_empty() { format!("Resident — {what}") } else { format!("Resident — {what}, looking at {hour}") };
    let hour = hour.as_str();
    let (summary, state) = match m.link() {
        Link::NoPipe => ("Resident — not started from the launcher".to_string(), "not_started"),
        Link::Waiting => ("Resident — waiting for the day".to_string(), "waiting"),
        Link::Live => (at("open"), "open"),
        Link::Private => ("Resident — open, Private mode is on".to_string(), "private"),
        Link::Closed => (at("open, no longer receiving"), "closed"),
    };
    // Whether a line is open or a look is out, never what was typed or found: those are the person's.
    View::new(summary).with("open", true).with("state", state).with("hour", hour).with("asking", m.typing() || m.looking())
}
