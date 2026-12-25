//! Yantrik Resident (experimental): your day as a river of light, from real records only (#1946, #1930 R0 and R1).
//!
//! The shell starts this app from the person's own press, with its standard input a pipe, and writes the day into
//! it (`yantrik-resident-wire`); the app asks nobody for anything: no socket, no file, no record. What it draws is
//! what it was given, and "open the real thing" is one line on its standard output that the shell answers or ignores.

use std::io::Write;
use std::sync::Arc;

use yantrik_app::app::{App, Boot, Changed, Event, Startup, WindowId};
use yantrik_app::control::View;
use yantrik_app::cx::{Cx, Inbound};
use yantrik_app::effects::Effects;
use yantrik_app::Refused;
use yantrik_resident_wire::reader::{Heard, Reader};

mod command;
mod describe;
pub mod labels;
pub mod model;
pub mod pace;
mod update;
mod view;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod scene_tests;

pub use command::Command;
pub use labels::TripNames;
pub use model::{Link, Model};

slint::include_modules!();
yantrik_app::window!(ResidentApp);

pub struct Resident;

/// Whether the standard input is a pipe, which is how the shell hands the day over. A terminal, `/dev/null` or a
/// file is not: started any other way, the app says so and shows nothing.
fn input_is_a_pipe() -> bool {
    use std::os::unix::fs::FileTypeExt;
    !cfg!(test) && std::fs::metadata("/proc/self/fd/0").map(|m| m.file_type().is_fifo()).unwrap_or(false)
}

/// One line on the standard output, for the shell to answer or ignore.
fn say(line: String) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(line.as_bytes());
    let _ = out.flush();
}

/// The one thread that reads the standard input (the picture is drawn on the UI thread: two threads in all).
fn listen(cx: &Cx<Resident>) {
    let post = cx.post();
    let spawned = std::thread::Builder::new().name("resident-input".into()).spawn(move || {
        let mut reader = Reader::new(std::io::stdin().lock());
        loop {
            let heard = reader.next_heard();
            let closed = heard == Heard::Closed;
            if post.post(Inbound::Command(Command::Heard(heard))).is_err() || closed {
                break;
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "Resident cannot listen to the desktop");
    }
}

impl App for Resident {
    type Ui = ResidentApp;
    type Model = Model;
    type Command = Command;
    type Settings = ();
    const ID: &'static str = "resident";
    // Its window is a plain `Window`, not the kit's `AppWindow`: it is the whole screen, nothing in it is see-through.
    const SEE_THROUGH_WINDOW: bool = false;

    fn model(_: &Boot<()>) -> Result<Model, Startup> {
        let link = if input_is_a_pipe() { Link::Waiting } else { Link::NoPipe };
        let mut m = Model::new(link, Arc::new(say));
        // For tests only (#1985): the scenes are not part of the app until the person has seen them.
        m.set_scenes(model::scenes_enabled(std::env::var("YANTRIK_RESIDENT_SCENES").ok().as_deref()));
        Ok(m)
    }

    fn wire(cx: &Cx<Self>) {
        let ui = cx.ui();
        view::wire(cx, &ui);
        drop(ui);
        if cx.read(|m| m.link() != Link::NoPipe) {
            listen(cx);
        }
    }

    fn start(m: &Model, fx: &mut Effects<Self>) {
        // Nothing runs until there is something to move: the timer follows the model's pace.
        if m.pace() != model::Pace::Still {
            fx.then(Command::Tick);
        }
    }

    fn update(m: &mut Model, command: Command, fx: &mut Effects<Self>) -> Result<(), Refused> {
        update::update(m, command, fx)
    }

    fn render(ui: &ResidentApp, _: WindowId, m: &Model, changed: &Changed) {
        view::render(ui, m, changed);
    }

    fn describe(m: &Model) -> View {
        describe::view(m)
    }

    fn event(event: Event<()>, _: &Model) -> Option<Command> {
        match event {
            Event::PrivacyChanged(on) => Some(Command::Private(on)),
            _ => None,
        }
    }
}
