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

#[cfg(test)]
mod tests;

const CHECK: Duration = Duration::from_millis(100);
const WAIT: &str = "One moment, starting speech recognition";
const SMALL: &str = "Using the smaller offline speech model.";
const INCOMPLETE: &str = "I missed part of that. Please try again.";
type Samples = Zeroizing<Vec<f32>>;
type Answer = Result<(String, Option<Confidence>), &'static str>;

static OWNER: OnceLock<Option<SyncSender<Option<Job>>>> = OnceLock::new();
static EPOCH: AtomicU64 = AtomicU64::new(0);
static ENDING: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

pub(super) fn ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

pub(super) fn retire() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn shutdown() {
    ENDING.store(true, Ordering::Release);
    super::disarm();
    if let Some(Some(owner)) = OWNER.get() {
        let _ = owner.try_send(None);
        let until = Instant::now() + Duration::from_secs(1);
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
            let (tx, rx) = sync_channel(1);
            std::thread::Builder::new()
                .name("speech-model".into())
                .spawn(move || {
                    serve(rx);
                    DONE.store(true, Ordering::Release);
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
        .ok_or(MODEL_MISSING)?;
    let (ready, loaded) = sync_channel(1);
    let live = Arc::new(());
    let (send, samples) = sync_channel(1);
    let (reply, answer) = sync_channel(1);
    let fallback = PathBuf::from(
        config
            .whisper_model_dir
            .as_deref()
            .unwrap_or("/opt/yantrik/models/whisper"),
    );
    owner
        .try_send(Some(Job {
            live: Arc::downgrade(&live),
            ticket,
            parakeet: supported(locale),
            fallback,
            ui: ui.clone(),
            ready,
            samples,
            reply,
        }))
        .map_err(|_| MODEL_MISSING)?;
    Ok(Turn {
        _live: live,
        ready: loaded,
        send,
        answer,
    })
}

impl Turn {
    pub(super) fn finish(self, pcm: Vec<f32>, ticket: Ticket, ui: &slint::Weak<App>) -> Answer {
        let pcm = Zeroizing::new(pcm);
        if !ticket.valid() {
            return Err(CANCELLED);
        }
        if !(1..=480_000).contains(&pcm.len()) || !pcm.iter().all(|x| x.is_finite()) {
            return Err(INCOMPLETE);
        }
        let waiting = self.ready.try_recv() == Err(TryRecvError::Empty);
        progress(ui, ticket, TRANSCRIBING, if waiting { WAIT } else { "" });
        // If loading failed, the owner already has an explanation for us.
        let _ = self.send.send(pcm);
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if !ticket.valid() {
                return Err(CANCELLED);
            }
            match self.answer.recv_timeout(CHECK) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Timeout) if Instant::now() < until => (),
                Err(_) => return Err(MODEL_MISSING),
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
            || !Room::read().start_small()
    }
}

fn serve(jobs: Receiver<Option<Job>>) {
    let mut cached: Option<Cached> = None;
    while !ending() {
        // With no model there is no timer to run. Shutdown wakes this receive.
        let next = if cached.is_none() {
            jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            jobs.recv_timeout(CHECK)
        };
        if cached.as_ref().is_some_and(Cached::expired) {
            cached = None;
        }
        let job = match next {
            Ok(Some(job)) => job,
            Ok(None) => break,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        let epoch = EPOCH.load(Ordering::SeqCst);
        if !job.ticket.valid() {
            continue;
        }
        let mut model = cached.take().filter(|c| c.epoch == epoch).map(|c| c.model);
        let mut count = 0;
        let answer = job.run(&mut model, &mut count);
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
        let _ = job.reply.send(answer);
    }
}

fn smaller(dir: &Path) -> Result<Model, &'static str> {
    if super::memory::under_pressure() || !Room::read().start_small() {
        return Err(MODEL_MISSING);
    }
    // The installer and updater own the local model directory. Never fetch
    // weights from the microphone path. Existing installs keep working during migration.
    let engine = WhisperEngine::from_dir(dir).map_err(|_| MODEL_MISSING)?;
    Ok(Model::Small(dir.to_owned(), Box::new(engine)))
}

impl Job {
    fn run(&self, model: &mut Option<Model>, count: &mut usize) -> Answer {
        let valid = || self.live.strong_count() != 0 && self.ticket.valid();
        if !valid() {
            return Err(CANCELLED);
        }
        let large = self.parakeet
            && (matches!(model, Some(Model::Large(_)))
                || (Room::read().start_large()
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
                *model = Worker::start(|| valid() && !super::memory::under_pressure())
                    .ok()
                    .map(Model::Large);
            }
            if !valid() {
                return Err(CANCELLED);
            }
            if model.is_none() {
                *model = Some(smaller(&self.fallback)?);
            }
        }
        let _ = self.ready.send(());
        let pcm = loop {
            if !valid() {
                return Err(CANCELLED);
            }
            if super::memory::under_pressure() || !Room::read().start_small() {
                *model = None;
                return Err(MODEL_MISSING);
            }
            match self.samples.recv_timeout(CHECK) {
                Ok(samples) => break samples,
                Err(RecvTimeoutError::Timeout) => (),
                Err(_) => return Err(CANCELLED),
            }
        };
        *count = pcm.len();
        if !valid() {
            return Err(CANCELLED);
        }
        if let Some(Model::Large(worker)) = model {
            progress(&self.ui, self.ticket, TRANSCRIBING, "");
            let result = worker.transcribe(&pcm, || valid() && !super::memory::under_pressure());
            if worker.is_stopped() {
                *model = None;
            }
            match result {
                Ok(text) => return Ok((text, None)),
                Err(_) if !valid() => return Err(CANCELLED),
                Err(_) => {
                    // Finish reaping before loading the fallback. Only the
                    // complete, still-current turn may be decoded a second time.
                    *model = None;
                    if !valid() {
                        return Err(CANCELLED);
                    }
                    progress(&self.ui, self.ticket, TRANSCRIBING, WAIT);
                    *model = Some(smaller(&self.fallback)?);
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
