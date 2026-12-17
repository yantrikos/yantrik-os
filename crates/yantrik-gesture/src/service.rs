//! Zero at rest: gesture mode off means no camera, no worker thread and no timer.
//!
//! The service's own thread only ever blocks in `poll(2)` on the socket (no timeout). Turning mode
//! on starts one worker thread, which opens the source (the camera) and runs it flat out; turning
//! mode off stops and joins that thread and drops the source, which closes the camera.

use crate::classify::{Classifier, Config};
use crate::socket::Hub;
use crate::types::{Gesture, Hand};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    On,
    Off,
}

/// A source of hands: a camera and a model, a recorded stream, a directory of images.
/// Dropping it must release whatever it holds (the camera).
pub trait LandmarkSource: Send {
    /// The next frame's time in ms and the hands in it; `None` at the end of a recording.
    fn next(&mut self) -> Result<Option<(u64, Vec<Hand>)>, String>;
}

/// Where gestures go. The only method takes a [`Gesture`].
pub trait Sink: Send + Sync {
    fn send(&self, g: &Gesture);
}

pub type Opener = Box<dyn Fn() -> Result<Box<dyn LandmarkSource>, String> + Send + Sync>;

struct Worker {
    stop: Arc<AtomicBool>,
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
        let stop = Arc::new(AtomicBool::new(false));
        let (open, sink, cfg, flag) = (
            self.open.clone(),
            self.sink.clone(),
            self.cfg.clone(),
            stop.clone(),
        );
        let join = std::thread::Builder::new()
            .name("gesture-worker".into())
            .spawn(move || {
                let mut src = match open() {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("yantrik-gesture: cannot open the source: {e}");
                        return;
                    }
                };
                let mut cl = Classifier::new(cfg);
                while !flag.load(Ordering::Relaxed) {
                    match src.next() {
                        Ok(Some((t, hands))) => {
                            for g in cl.update(t, &hands) {
                                sink.send(&g);
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            eprintln!("yantrik-gesture: {e}");
                            break;
                        }
                    }
                }
                // `src` drops here: the camera closes before the thread is gone.
            })
            .expect("a thread");
        self.worker = Some(Worker { stop, join });
    }

    /// Waits for a worker whose source will end by itself (a recording), then leaves gesture mode off.
    pub fn finish(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = w.join.join();
        }
    }

    fn stop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.join.join();
        }
    }

    /// Runs on the calling thread until the process ends: blocks in poll on the socket only.
    pub fn serve(&mut self, hub: &Hub) -> ! {
        loop {
            let mut fds = vec![libc::pollfd {
                fd: hub.listener_fd(),
                events: libc::POLLIN,
                revents: 0,
            }];
            fds.extend(hub.client_fds().into_iter().map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            }));
            // SAFETY: `fds` is a valid array of the length given; -1 blocks until something happens.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
            if r < 0 {
                continue;
            }
            if fds[0].revents & libc::POLLIN != 0 {
                hub.accept();
            }
            if let Some(m) = hub.read_clients() {
                self.set_mode(m);
            }
            // A worker that ended by itself (a recording ran out, the camera failed) is cleaned up.
            if self.worker.as_ref().is_some_and(|w| w.join.is_finished()) {
                self.stop();
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}
