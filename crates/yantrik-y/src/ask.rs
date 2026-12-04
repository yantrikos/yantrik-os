//! The bubble's ask: the typed line, and the worker that talks to the shell.
//!
//! The shell is slow to answer (a model turn), so the calls run on a worker thread that sends what
//! it reads back to the event loop. A worker belongs to one ask (`generation`); once the bubble
//! asks again or is closed its generation is stale, and it stops and says nothing more.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::calloop::channel::Sender;

use crate::flow::{Picture, Sees};
use crate::shell::{self, Reading};

/// The most characters typed into the bubble.
pub const MOST_TYPED: usize = 300;
/// How often the answer is read while it is coming.
pub const EVERY: Duration = Duration::from_millis(150);
/// The longest a turn is waited for.
///
/// The read of the window runs on the turn's thread now, and a card left unanswered takes up to 45 s
/// of it, before the model's own 150 s.
pub const PATIENCE: Duration = Duration::from_secs(240);

/// What a worker tells the event loop.
pub enum Msg {
    Reading(u64, Reading),
    /// What the shell read of the window, once it has taken the ask.
    Sees(u64, Sees),
    Failed(u64, String),
}

/// The question as it is asked: at most [`MOST_TYPED`] characters, and its line breaks (Shift+Enter)
/// made spaces.
pub fn clip(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(MOST_TYPED)
        .collect()
}

/// Whether an ask may start now. Private mode ends it: nothing about a window is sent while the
/// person has paused the Mind.
pub fn allowed(private: bool) -> Result<(), &'static str> {
    if private {
        Err("Private mode is on, so I won't look at this window.")
    } else {
        Ok(())
    }
}

/// Everything one ask needs, owned by its worker.
pub struct Ask {
    pub generation: u64,
    pub question: String,
    pub app: String,
    pub title: String,
    pub picture: Option<Picture>,
    /// How it was asked; the shell writes it in its audit line.
    pub gesture: crate::flow::Gesture,
    /// The window's Wayland client pid, as the compositor reported it (0: not told).
    pub pid: i32,
    pub dir: PathBuf,
}

/// Run an ask on a thread of its own. `current` holds the generation that is wanted now.
pub fn start(ask: Ask, current: Arc<AtomicU64>, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let generation = ask.generation;
        let stale = || current.load(Ordering::SeqCst) != generation;
        // Once written, the raw pixels are not needed: take them out and drop them at once.
        let mut ask = ask;
        let picture = ask.picture.take();
        let written = match picture
            .as_ref()
            .map(|p| shell::write_picture(&ask.dir, p))
            .transpose()
        {
            Ok(path) => path,
            Err(why) => {
                let _ = tx.send(Msg::Failed(generation, why));
                return;
            }
        };
        drop(picture);
        let path = written.as_ref().map(|(p, _)| p.clone());
        let turn = match shell::ask(
            &ask.question,
            &ask.app,
            &ask.title,
            written.as_ref().map(|(p, h)| (p.as_path(), h.as_str())),
            ask.gesture,
            ask.pid,
        ) {
            Ok((turn, sees)) => {
                let _ = tx.send(Msg::Sees(generation, sees));
                turn
            }
            Err(why) => {
                // The shell never took it, so the file is ours to remove.
                if let Some(p) = &path {
                    shell::remove_picture(p);
                }
                let _ = tx.send(Msg::Failed(generation, why));
                return;
            }
        };
        let started = Instant::now();
        let mut sent: Option<Sees> = None;
        // Every way out of the loop but a finished turn cancels it (review of #1513, R1).
        let mut ends = CancelUnlessDone { turn: &turn, done: false };
        loop {
            std::thread::sleep(EVERY);
            if stale() {
                shell::cancel(&turn);
                return;
            }
            if started.elapsed() > PATIENCE {
                shell::cancel(&turn);
                let _ = tx.send(Msg::Failed(generation, "That took too long.".into()));
                return;
            }
            match shell::read(&turn) {
                Ok(reading) => {
                    // The scope line comes with the turn's first progress, and again if it changes.
                    if let Some(sees) = reading.sees.filter(|s| sent != Some(*s)) {
                        sent = Some(sees);
                        let _ = tx.send(Msg::Sees(generation, sees));
                    }
                    let done = reading.done;
                    ends.done = done;
                    if tx.send(Msg::Reading(generation, reading)).is_err() || done {
                        return;
                    }
                }
                Err(why) => {
                    let _ = tx.send(Msg::Failed(generation, why));
                    return;
                }
            }
        }
    });
}

/// Cancels the shell's turn when the poll loop is left without the turn having finished: a failed
/// read, a closed channel, or a panic. A crash or a kill cannot run this; the shell stops wanting a
/// turn nobody polls (`POLL_WITHIN`).
struct CancelUnlessDone<'a> {
    turn: &'a str,
    done: bool,
}

impl Drop for CancelUnlessDone<'_> {
    fn drop(&mut self) {
        if !self.done {
            shell::cancel(self.turn);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_mode_stops_an_ask() {
        assert!(allowed(false).is_ok());
        assert!(allowed(true).is_err());
        // submit() asks the question before it starts any worker, and closes the bubble on no.
        let src = include_str!("app.rs");
        let submit = &src[src.find("pub(crate) fn submit(").unwrap()..];
        let (gate, start) = (
            submit.find("ask::allowed(").unwrap(),
            submit.find("ask::start(").unwrap(),
        );
        assert!(
            gate < start,
            "Private mode is read before the worker starts"
        );
        assert!(submit[gate..start].contains("close_bubble()"));
    }

    #[test]
    fn a_stale_or_given_up_ask_tells_the_shell_to_stop_the_turn() {
        // N1: the shell must not send for a bubble that is gone.
        let src = include_str!("ask.rs");
        let body = &src[src.find("let started = Instant::now();").unwrap()..src.find("#[cfg(test)]").unwrap()];
        let (stale, patience) = (body.find("if stale()").unwrap(), body.find("if started.elapsed() > PATIENCE").unwrap());
        assert!(body[stale..patience].contains("shell::cancel(&turn)"), "stale");
        assert!(body[patience..].split("match shell::read").next().unwrap().contains("shell::cancel(&turn)"), "patience");
        assert_eq!(shell::cancel_args("w1"), serde_json::json!({ "turn": "w1" }));
    }

    #[test]
    fn every_way_out_of_the_poll_loop_but_a_finished_turn_cancels() {
        // R1: the guard is made before the loop, is disarmed only by `done`, and cancels on drop.
        let src = include_str!("ask.rs");
        let end = src.find("#[cfg(test)]").unwrap();
        let body = &src[src.find("let started = Instant::now();").unwrap()..end];
        let (guard, looped) = (body.find("CancelUnlessDone {").unwrap(), body.find("loop {").unwrap());
        assert!(guard < looped, "armed before the first poll");
        assert!(body.contains("ends.done = done;"));
        assert_eq!(body.matches("ends.done =").count(), 1, "only a finished turn disarms it");
        let drop_body = &src[src.find("impl Drop for CancelUnlessDone").unwrap()..end];
        assert!(drop_body.contains("if !self.done") && drop_body.contains("shell::cancel(self.turn)"));
        // Every `return` in the loop is either after the guard (cancelling on drop) or `done`.
        assert!(body[looped..].matches("return;").count() >= 4);
    }

    #[test]
    fn a_question_turns_its_lines_to_spaces_and_stays_within_the_limit() {
        assert_eq!(clip("why\u{1b}\n this?"), "why  this?");
        assert_eq!(clip("a\nb"), "a b");
        assert_eq!(clip(&"x".repeat(1000)).chars().count(), MOST_TYPED);
    }
}
