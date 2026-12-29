//! The voice that is installed, behind `yantrik_aloud::Voice` (#2111, 1a): the Piper voice of `wire/onboarding.rs`'s
//! `speak`, made one sentence at a time into sound and played through `aplay`, so that the sound can be cut at once.
//! All of it stays on the machine. Parts 1b (Kokoro) and 1c (a server of one's own) add another maker beside this one.
//!
//! Both programs are kept: Piper's process while it makes a sentence, `aplay`'s while it plays one. A stop (Esc, a new question, the
//! lock, the end of the shell) ends both, so that the next answer never waits for an old sentence. The ending (`kill` and `wait`)
//! runs on a thread of its own, never on the one that drew the screen and asked for the quiet.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use yantrik_aloud::ending::{end_in_background, wait_for_endings};
use yantrik_aloud::{Sound, Voice};

const MODELS: &str = "/opt/yantrik/models/tts";

fn piper() -> Option<&'static yantrik_ml::PiperTTS> {
    static PIPER: OnceLock<Option<yantrik_ml::PiperTTS>> = OnceLock::new();
    PIPER.get_or_init(|| yantrik_ml::PiperTTS::from_dir(Path::new(MODELS)).ok()).as_ref()
}

/// What was last found of the sound output (a card or a sink), and whether a look for it is out.
static OUTPUT: AtomicBool = AtomicBool::new(false);
static LOOKING: AtomicBool = AtomicBool::new(false);

/// Whether a sound card is there: a line `0 [PCH ]: ...` of `/proc/asound/cards` (the file says "no soundcards" when there is none).
fn has_a_card() -> bool {
    std::fs::read_to_string("/proc/asound/cards").is_ok_and(|text| text.lines().any(|l| l.trim_start().split_whitespace().next().is_some_and(|n| n.parse::<u32>().is_ok())))
}

/// Whether the sound server lists a sink that is heard (a Bluetooth speaker, an HDMI screen, a card; not the capture sink of our own image). `pactl` is given a second to answer.
fn has_a_sink() -> bool {
    let Ok(mut child) = Command::new("pactl") // fixed-program: pactl
        .args(["list", "short", "sinks"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(out) = out.as_mut() {
            let _ = out.read_to_string(&mut text);
        }
        text
    });
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end && child.try_wait().ok().flatten().is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    reader.join().is_ok_and(|text| yantrik_aloud::output::has_a_real_sink(&text))
}

/// Ask again whether there is a sound output (not whether the program that plays it exists). Called when Settings opens and at the start
/// of a spoken answer. A card is found at once; a sink is asked for on a thread of its own, since the sound server may be slow.
pub fn look_again() {
    if has_a_card() {
        OUTPUT.store(true, Ordering::SeqCst);
        return;
    }
    if LOOKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("yos-aloud-look".into()).spawn(|| {
        OUTPUT.store(has_a_sink(), Ordering::SeqCst);
        LOOKING.store(false, Ordering::SeqCst);
    });
}

/// The same, and the answer is known when this returns: for a thread that may wait (the note in Settings).
pub fn look_now() {
    OUTPUT.store(has_a_card() || has_a_sink(), Ordering::SeqCst);
}

/// Whether a sound output was found by the last look. Where none was and a look is out (the start of an answer asked for it), that look
/// is waited for, a second at most: a sink that appeared since the last one (a speaker that was just connected) is found before the
/// first words of an answer are dropped for want of one.
pub fn has_output() -> bool {
    let until = Instant::now() + Duration::from_millis(1200);
    while !OUTPUT.load(Ordering::SeqCst) && LOOKING.load(Ordering::SeqCst) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    OUTPUT.load(Ordering::SeqCst)
}

/// Why nothing can be said, in words for Settings; `None` when a voice and a sound output are there.
pub fn unavailable() -> Option<&'static str> {
    if piper().is_none() {
        Some("No voice is installed.")
    } else if !has_output() {
        Some("This computer has no sound output.")
    } else {
        None
    }
}

/// The one voice of the shell: the speaker and the end of the shell hold the same.
pub fn voice() -> Arc<PiperVoice> {
    static VOICE: OnceLock<Arc<PiperVoice>> = OnceLock::new();
    VOICE.get_or_init(Default::default).clone()
}

#[derive(Default)]
struct Programs {
    /// Piper, while it makes a sentence (its pipes are with the thread that makes).
    piper: Option<Child>,
    /// `aplay`, while it plays one.
    aplay: Option<Child>,
}

#[derive(Default)]
pub struct PiperVoice {
    programs: Mutex<Programs>,
}

impl PiperVoice {
    fn programs(&self) -> MutexGuard<'_, Programs> {
        self.programs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self) -> Vec<Child> {
        let mut kept = self.programs();
        [kept.piper.take(), kept.aplay.take()].into_iter().flatten().collect()
    }

    /// The shell ends: both programs are ended and waited for, for at most `limit` (never on the thread that draws). A stop that was
    /// asked a moment ago handed its programs to a thread already, so there may be none left to take: the endings that are under way
    /// are counted by the crate, and waited for.
    pub fn end_all(&self, limit: Duration) {
        end_in_background(self.take());
        wait_for_endings(limit);
    }
}

impl Voice for PiperVoice {
    fn make(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        let piper = piper().ok_or("no voice is installed")?;
        if !live() {
            return Err("stopped".into());
        }
        let mut child = piper.raw_command().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        self.programs().piper = Some(child);
        // A stop that came before the program was kept here is heard now: it is ended at once, not when the sentence is made.
        if !live() {
            end_in_background(self.take());
            return Err("stopped".into());
        }
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(sentence.as_bytes());
        }
        let mut data = Vec::new();
        let read = stdout.ok_or("no output")?.read_to_end(&mut data);
        // A stop ended the program and took it: nothing is made.
        let mut child = self.programs().piper.take().ok_or("stopped")?;
        let status = child.wait().map_err(|e| e.to_string())?;
        if read.is_err() || !status.success() {
            return Err("the voice failed".into());
        }
        Ok(Sound { data, rate: piper.sample_rate() })
    }

    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        // A stop that came before the program began (while this sentence was made, or waited) is heard here.
        if !live() {
            return;
        }
        let spawned = Command::new("aplay") // fixed-program: aplay
            .args(["-r", &sound.rate.to_string(), "-f", "S16_LE", "-t", "raw", "-q", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else { return };
        let stdin = child.stdin.take();
        let data = sound.data.clone();
        // On a thread of its own: a pipe that is full must not hold up the stop.
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(&data);
            }
        });
        self.programs().aplay = Some(child);
        loop {
            let mut kept = self.programs();
            let Some(child) = kept.aplay.as_mut() else { return }; // a stop took it, and ends it
            if !live() {
                let mut child = kept.aplay.take();
                drop(kept);
                if let Some(child) = child.as_mut() {
                    let _ = child.kill();
                    let _ = child.wait(); // the player's own thread, not the one that draws
                }
                return;
            }
            if child.try_wait().ok().flatten().is_some() || child.try_wait().is_err() {
                kept.aplay = None;
                return;
            }
            drop(kept);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Both programs are ended, on a thread of their own: this is asked from the thread that draws.
    fn stop(&self) {
        end_in_background(self.take());
    }
}
