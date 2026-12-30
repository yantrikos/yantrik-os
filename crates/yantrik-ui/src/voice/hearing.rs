//! One owner for both recognizers. Only this background thread loads, decodes
//! or drops a model. A press queues no audio until the microphone is closed.
use super::{
    memory::Room, progress, App, Ticket, VoiceConfig, CANCELLED, MODEL_MISSING, TRANSCRIBING,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};
use yantrik_hearing::Worker;
use yantrik_ml::WhisperEngine;
use yantrik_say::heard::Confidence;
use zeroize::Zeroizing;

mod inbox;
use inbox::Inbox;
#[cfg(test)]
mod tests;

const SLOW: &str = "Speech recognition took too long. Please try again or type.";
const CHECK: Duration = Duration::from_millis(100);
const WAIT: &str = "One moment, starting speech recognition";
const SMALL: &str = "Using the smaller offline speech model.";
pub(super) const INCOMPLETE: &str = "I missed part of that. Please try again.";
struct Samples {
    sent: Instant,
    samples: Zeroizing<Vec<f32>>,
}
type Answer = Result<(String, Option<Confidence>), &'static str>;

static OWNER: OnceLock<Option<Arc<Inbox<Job>>>> = OnceLock::new();
static EPOCH: AtomicU64 = AtomicU64::new(0);
static ENDING: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

pub(super) fn ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

pub(super) fn retire() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn begin_shutdown() {
    ENDING.store(true, Ordering::Release);
    super::disarm();
    if let Some(Some(owner)) = OWNER.get() {
        owner.stop();
    }
}

pub(crate) fn wait_until(until: Instant) {
    if let Some(Some(_)) = OWNER.get() {
        while !DONE.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(
                Duration::from_millis(5).min(until.saturating_duration_since(Instant::now())),
            );
        }
    }
}

pub(super) struct Turn {
    // Dropping the turn (including a failed capture) cancels a load in progress.
    _live: Arc<()>,
    ready: Receiver<()>,
    /// The signal of `ready` was seen (it comes once).
    loaded: std::cell::Cell<bool>,
    send: SyncSender<Samples>,
    answer: Receiver<Answer>,
}

struct Job {
    live: Weak<()>,
    ticket: Ticket,
    parakeet: bool,
    fallback: PathBuf,
    ui: slint::Weak<App>,
    ready: SyncSender<()>,
    samples: Receiver<Samples>,
    reply: SyncSender<Answer>,
}

fn supported(locale: &str) -> bool {
    // Intersection of the desktop locales and Parakeet TDT v3 languages.
    matches!(locale, "en" | "es" | "fr" | "de" | "pt")
}

pub(super) fn begin(
    ticket: Ticket,
    locale: &str,
    config: &VoiceConfig,
    ui: &slint::Weak<App>,
) -> Result<Turn, &'static str> {
    let owner = OWNER
        .get_or_init(|| {
            let inbox = Arc::new(Inbox::new());
            let rx = inbox.clone();
            std::thread::Builder::new()
                .name("speech-model".into())
                .spawn(move || {
                    serve(rx);
                    DONE.store(true, Ordering::Release);
                })
                .ok()?;
            Some(inbox)
        })
        .as_ref()
        .ok_or(MODEL_MISSING)?;
    let (ready, loaded) = sync_channel(1);
    let live = Arc::new(());
    let (send, samples) = sync_channel(1);
    let (reply, answer) = sync_channel(1);
    let fallback = config.whisper_dir().to_owned();
    if !owner.replace(
        Job {
            live: Arc::downgrade(&live),
            ticket,
            parakeet: supported(locale),
            fallback,
            ui: ui.clone(),
            ready,
            samples,
            reply,
        },
        || ticket.valid(),
    ) {
        return Err(CANCELLED);
    }
    Ok(Turn {
        _live: live,
        ready: loaded,
        loaded: std::cell::Cell::new(false),
        send,
        answer,
    })
}

impl Turn {
    // Before we supply samples only a failed load can have answered.
    // Never wait for loading on the capture path.
    pub(super) fn check_load(&self) -> Result<(), &'static str> {
        match self.answer.try_recv() {
            Err(TryRecvError::Empty) => Ok(()),
            Ok(Err(reason)) => Err(reason),
            _ => Err(MODEL_MISSING),
        }
    }

    /// Whether the ears are loaded (a failed load is not): the voice loads after them, not in the same second.
    pub(super) fn loaded(&self) -> bool {
        if !self.loaded.get() && self.ready.try_recv().is_ok() {
            self.loaded.set(true);
        }
        self.loaded.get()
    }

    pub(super) fn finish(self, pcm: Vec<f32>, ticket: Ticket, ui: &slint::Weak<App>) -> Answer {
        let pcm = Zeroizing::new(pcm);
        if !ticket.valid() {
            return Err(CANCELLED);
        }
        if !(1..=480_000).contains(&pcm.len()) || !pcm.iter().all(|x| x.is_finite()) {
            return Err(INCOMPLETE);
        }
        let waiting = !self.loaded.get() && self.ready.try_recv() == Err(TryRecvError::Empty);
        progress(ui, ticket, TRANSCRIBING, if waiting { WAIT } else { "" });
        // If loading failed, the owner already has an explanation for us.
        let _ = self.send.send(Samples {
            sent: Instant::now(),
            samples: pcm,
        });
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if !ticket.valid() {
                return Err(CANCELLED);
            }
            match self.answer.recv_timeout(CHECK) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Timeout) if Instant::now() < until => (),
                Err(RecvTimeoutError::Timeout) => return Err(SLOW),
                Err(RecvTimeoutError::Disconnected) => return Err(MODEL_MISSING),
            }
        }
    }
}

enum Model {
    Large(Worker),
    Small(PathBuf, Box<WhisperEngine>),
}

struct Cached {
    model: Model,
    epoch: u64,
    until: Instant,
}

impl Cached {
    fn expired(&self) -> bool {
        self.epoch != EPOCH.load(Ordering::SeqCst)
            || self.until <= Instant::now()
            || super::memory::under_pressure()
            || !Room::read().can_decode()
    }
}

#[derive(Default)]
struct Backoff(Option<Instant>);

impl Backoff {
    fn ready(&self, now: Instant) -> bool {
        self.0.is_none_or(|at| now >= at)
    }

    fn failed(&mut self, now: Instant, kind: &yantrik_hearing::Error) {
        if *kind != yantrik_hearing::Error::Cancelled {
            self.0 = Some(now + Duration::from_secs(600));
        }
    }
}

fn serve(jobs: Arc<Inbox<Job>>) {
    let mut cached: Option<Cached> = None;
    let mut retry = Backoff::default();
    while !ending() {
        let next = jobs.take(cached.as_ref().map(|c| {
            c.until
                .saturating_duration_since(Instant::now())
                .min(Duration::from_secs(1))
        }));
        if cached.as_ref().is_some_and(Cached::expired) {
            cached = None;
        }
        let Some(job) = next else { continue };
        let epoch = EPOCH.load(Ordering::SeqCst);
        if !job.ticket.valid() {
            continue;
        }
        let mut model = cached.take().filter(|c| c.epoch == epoch).map(|c| c.model);
        let mut count = 0;
        let answer = job.run(&mut model, &mut count, &mut retry);
        let _ = job.reply.send(answer);
        let keep = Room::read().keep(count);
        if !keep.is_zero()
            && !super::memory::under_pressure()
            && epoch == EPOCH.load(Ordering::SeqCst)
            && !ending()
        {
            cached = model.take().map(|model| Cached {
                model,
                epoch,
                until: Instant::now() + keep,
            });
        }
        drop(model);
    }
}

fn smaller(dir: &Path) -> Result<Model, &'static str> {
    if super::memory::under_pressure() || !Room::read().can_load(dir) {
        return Err(MODEL_MISSING);
    }
    // The installer and updater own the local model directory. Never fetch
    // weights from the microphone path. Existing installs keep working during migration.
    let start = Instant::now();
    let engine = WhisperEngine::from_dir(dir).map_err(|e| {
        let kind = e
            .downcast_ref::<std::io::Error>()
            .map(|e| e.kind())
            .unwrap_or(std::io::ErrorKind::InvalidData);
        tracing::warn!(
            model = "whisper",
            load_ms = start.elapsed().as_millis() as u64,
            ?kind,
            "Local speech model load failed"
        );
        MODEL_MISSING
    })?;
    Ok(Model::Small(dir.to_owned(), Box::new(engine)))
}

impl Job {
    fn run(&self, model: &mut Option<Model>, count: &mut usize, retry: &mut Backoff) -> Answer {
        let valid = || self.live.strong_count() != 0 && self.ticket.valid();
        if !valid() {
            return Err(CANCELLED);
        }
        let large = self.parakeet
            && (matches!(model, Some(Model::Large(_)))
                || (retry.ready(Instant::now())
                    && Room::read().start_large()
                    && Path::new("/opt/yantrik/lib/hearing/yantrik-hearing").is_file()
                    && Path::new("/opt/yantrik/models/parakeet/encoder.int8.onnx").is_file()));
        let reuse = match model.as_ref() {
            Some(Model::Large(_)) => large,
            Some(Model::Small(dir, _)) => !large && dir == &self.fallback,
            None => false,
        };
        if !reuse {
            *model = None;
            if large && valid() {
                let start = Instant::now();
                match Worker::start(|| valid() && !super::memory::under_pressure()) {
                    Ok(worker) => *model = Some(Model::Large(worker)),
                    Err(yantrik_hearing::Error::Cancelled) => (),
                    Err(kind) => {
                        retry.failed(Instant::now(), &kind);
                        tracing::warn!(
                            model = "parakeet",
                            load_ms = start.elapsed().as_millis() as u64,
                            ?kind,
                            "Local speech model load failed"
                        );
                    }
                }
            }
            if !valid() {
                return Err(CANCELLED);
            }
            if model.is_none() {
                *model = Some(smaller(&self.fallback)?);
            }
        }
        let loaded = Instant::now();
        let _ = self.ready.send(());
        let pcm = loop {
            if !valid() {
                return Err(CANCELLED);
            }
            if super::memory::under_pressure() || !Room::read().can_decode() {
                *model = None;
                return Err(MODEL_MISSING);
            }
            match self.samples.recv_timeout(CHECK) {
                Ok(samples) => break samples,
                Err(RecvTimeoutError::Timeout) => (),
                Err(_) => return Err(CANCELLED),
            }
        };
        *count = pcm.samples.len();
        if !valid() {
            return Err(CANCELLED);
        }
        let mut wait = loaded.saturating_duration_since(pcm.sent);
        let pcm = pcm.samples;
        let started = Instant::now();
        let timing = |wait: Duration, extra: Duration| {
            tracing::info!(
                model_wait_ms = wait.as_millis() as u64,
                stt_ms = started.elapsed().saturating_sub(extra).as_millis() as u64,
                "Speech recognition timing"
            );
        };
        let mut extra = Duration::ZERO;
        if let Some(Model::Large(worker)) = model {
            progress(&self.ui, self.ticket, TRANSCRIBING, "");
            let result = worker.transcribe(&pcm, || valid() && !super::memory::under_pressure());
            if worker.is_stopped() {
                *model = None;
            }
            match result {
                Ok(text) => {
                    timing(wait, extra);
                    return Ok((text, None));
                }
                Err(_) if !valid() => return Err(CANCELLED),
                Err(kind) => {
                    // Finish reaping before loading the fallback. Only the
                    // complete, still-current turn may be decoded a second time.
                    retry.failed(Instant::now(), &kind);
                    let start = Instant::now();
                    *model = None;
                    if !valid() {
                        return Err(CANCELLED);
                    }
                    progress(&self.ui, self.ticket, TRANSCRIBING, WAIT);
                    *model = Some(smaller(&self.fallback)?);
                    extra = start.elapsed();
                    wait += extra;
                }
            }
        }
        let Some(Model::Small(_, engine)) = model else {
            return Err(MODEL_MISSING);
        };
        if !valid() {
            return Err(CANCELLED);
        }
        if super::memory::under_pressure() {
            return Err(MODEL_MISSING);
        }
        progress(&self.ui, self.ticket, TRANSCRIBING, SMALL);
        let result = engine
            .transcribe_with_progress(&pcm, |prefix| {
                if !valid() || super::memory::under_pressure() {
                    return false;
                }
                progress(&self.ui, self.ticket, TRANSCRIBING, prefix);
                true
            })
            .map_err(|_| "I couldn’t transcribe that request.")?;
        timing(wait, extra);
        Ok((
            result.text,
            Some(Confidence {
                avg_logprob: result.avg_logprob,
                no_speech_prob: result.no_speech_prob,
                min_token_logprob: result.min_token_logprob,
            }),
        ))
    }
}
