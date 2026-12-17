//! Zero at rest: gesture mode off means no camera, no worker thread and no timer.
//!
//! The service's own thread only ever blocks in `poll(2)` on the socket (no timeout). Turning mode
//! on starts one worker thread, which opens the source (the camera) and runs it flat out; turning
//! mode off stops and joins that thread and drops the source, which closes the camera.

use crate::classify::{Classifier, Config};
use crate::socket::Hub;
use crate::types::{Gesture, Hand};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    Off,
}

/// Why the camera is not (or no longer) giving hands. A fixed vocabulary: the wire never carries
/// an error string, which could hold a path or a device name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The models would not load.
    Model,
    /// The camera would not open (missing, busy, no permission).
    Device,
    /// The camera stopped giving frames while open (unplugged, a read failed).
    Lost,
    /// Gesture mode went off while the camera was opening. Not a failure; never reported.
    Cancelled,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::Model => "model",
            Why::Device => "device",
            Why::Lost => "lost",
            Why::Cancelled => "cancelled",
        }
    }
}

/// Why an [`Opener`] gave nothing: a reason for the wire and a detail for the log only.
#[derive(Debug)]
pub struct OpenError {
    pub why: Why,
    pub detail: String,
}

impl OpenError {
    pub fn new(why: Why, detail: impl Into<String>) -> Self {
        OpenError {
            why,
            detail: detail.into(),
        }
    }
}

/// The camera's actual lifetime, as it happened: this drives the camera light and the
/// "used locally, nothing sent" entry in "What left this machine". `Open` is said only when the
/// device is open and the models are loaded; `Closed` only after the device was released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Opening,
    Open,
    Failed(Why),
    Closed,
}

impl Status {
    /// One line of the wire, with its newline: `{"camera":"open"}`.
    pub fn wire(&self) -> String {
        match self {
            Status::Opening => "{\"camera\":\"opening\"}\n".into(),
            Status::Open => "{\"camera\":\"open\"}\n".into(),
            Status::Closed => "{\"camera\":\"closed\"}\n".into(),
            Status::Failed(w) => format!("{{\"camera\":\"failed\",\"why\":\"{}\"}}\n", w.name()),
        }
    }
}

/// A source of hands: a camera and a model, a recorded stream, a directory of images.
/// Dropping it must release whatever it holds (the camera).
pub trait LandmarkSource: Send {
    /// The next frame's time in ms and the hands in it; `None` at the end of a recording, or when
    /// `cancel` was set. A source that waits (a camera) must wake and return within about a
    /// frame's time of `cancel` being set, and must not hand over what it read after that.
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String>;
}

/// Where gestures go. The only gesture method takes a [`Gesture`].
pub trait Sink: Send + Sync {
    /// Delivers a gesture. `false` means the channel is gone: gesture mode must end.
    fn send(&self, g: &Gesture) -> bool;
    /// Reports the camera's lifetime.
    fn status(&self, _s: Status) {}
}

/// Opens the source (loads the models, opens the camera). It is given `cancel` and must look at it
/// before it opens the device, and give up when it is set.
pub type Opener =
    Box<dyn Fn(&AtomicBool) -> Result<Box<dyn LandmarkSource>, OpenError> + Send + Sync>;

/// A session's way to the sink. Closing it is final and atomic with delivery: once `close`
/// returns, no gesture of this session reaches the sink, whatever the worker is doing.
struct Gate {
    live: Mutex<bool>,
    sink: Arc<dyn Sink>,
}

impl Gate {
    fn gesture(&self, g: &Gesture) -> bool {
        let live = self.live.lock().unwrap();
        *live && self.sink.send(g)
    }
    fn status(&self, s: Status) {
        self.sink.status(s);
    }
    fn close(&self) {
        *self.live.lock().unwrap() = false;
    }
}

struct Worker {
    cancel: Arc<AtomicBool>,
    gate: Arc<Gate>,
    join: JoinHandle<()>,
}

pub struct Service {
    open: Arc<Opener>,
    sink: Arc<dyn Sink>,
    cfg: Config,
    worker: Option<Worker>,
}

impl Service {
    pub fn new(open: Opener, sink: Arc<dyn Sink>, cfg: Config) -> Service {
        Service {
            open: Arc::new(open),
            sink,
            cfg,
            worker: None,
        }
    }

    pub fn is_on(&self) -> bool {
        self.worker.is_some()
    }

    pub fn set_mode(&mut self, mode: Mode) {
        // A worker that ended by itself (a recording ran out, the camera failed) is not "on".
        if self.worker.as_ref().is_some_and(|w| w.join.is_finished()) {
            self.stop();
        }
        match (mode, self.worker.is_some()) {
            (Mode::On, false) => self.start(),
            (Mode::Off, true) => self.stop(),
            _ => {}
        }
    }

    fn start(&mut self) {
        let cancel = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(Gate {
            live: Mutex::new(true),
            sink: self.sink.clone(),
        });
        let (open, cfg, flag, g) = (
            self.open.clone(),
            self.cfg.clone(),
            cancel.clone(),
            gate.clone(),
        );
        let join = std::thread::Builder::new()
            .name("gesture-worker".into())
            .spawn(move || run(&open, cfg, &flag, &g))
            .expect("a thread");
        self.worker = Some(Worker { cancel, gate, join });
    }

    /// Waits for a worker whose source will end by itself (a recording), then leaves gesture mode off.
    pub fn finish(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = w.join.join();
        }
    }

    /// Ends the session: no gesture of it is delivered after the gate closes, the source is told
    /// to stop, and the worker is joined (so the camera is closed, and `Closed` said, on return).
    fn stop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.gate.close();
            w.cancel.store(true, Ordering::SeqCst);
            let _ = w.join.join();
        }
    }
}

/// The worker: open, run, close; telling the sink what the camera actually did.
fn run(open: &Opener, cfg: Config, cancel: &AtomicBool, gate: &Gate) {
    gate.status(Status::Opening);
    if cancel.load(Ordering::SeqCst) {
        gate.status(Status::Closed);
        return;
    }
    let mut src = match open(cancel) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("yantrik-gesture: cannot open the source: {}", e.detail);
            if e.why != Why::Cancelled {
                gate.status(Status::Failed(e.why));
            }
            gate.status(Status::Closed);
            return;
        }
    };
    let mut failed = None;
    if !cancel.load(Ordering::SeqCst) {
        gate.status(Status::Open);
        let mut cl = Classifier::new(cfg);
        'frames: while !cancel.load(Ordering::SeqCst) {
            match src.next(cancel) {
                Ok(Some((t, hands))) => {
                    for g in cl.update(t, &hands) {
                        // Off may have come while this frame was read: nothing of it is delivered.
                        if cancel.load(Ordering::SeqCst) || !gate.gesture(&g) {
                            // A gone channel ends the session; the loop test sees `cancel`.
                            cancel.store(true, Ordering::SeqCst);
                            break 'frames;
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    eprintln!("yantrik-gesture: {e}");
                    failed = Some(Why::Lost);
                    break;
                }
            }
        }
    }
    // The camera closes here, before `Closed` is said.
    drop(src);
    if let Some(w) = failed {
        gate.status(Status::Failed(w));
    }
    gate.status(Status::Closed);
}

impl Service {
    /// Runs on the calling thread: blocks in poll on the sockets only. Returns when the shell's
    /// inherited control channel is lost (the shell exited or closed it): gesture mode is off then
    /// and there is nobody to serve. A bound socket (development) goes on waiting for a new control.
    pub fn serve(&mut self, hub: &Hub) {
        loop {
            let mut fds = Vec::new();
            if let Some(fd) = hub.listener_fd() {
                fds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            if let Some(fd) = hub.control_fd() {
                fds.push(libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            // SAFETY: `fds` is a valid array of the length given; -1 blocks until something happens.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
            if r < 0 {
                continue;
            }
            if hub.listener_fd().is_some() {
                hub.accept();
            }
            let heard = hub.read_control();
            if let Some(m) = heard.mode {
                self.set_mode(m);
            }
            // A worker that ended by itself (a recording ran out, the camera failed) is cleaned up.
            if self.worker.as_ref().is_some_and(|w| w.join.is_finished()) {
                self.stop();
            }
            // The shell's channel failed under a write (the worker saw it first): off, and done.
            if hub.is_inherited() && !hub.has_control() {
                self.stop();
                return;
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}
