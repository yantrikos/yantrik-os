//! The voice that is installed, behind `yantrik_aloud::Voice` (#2111, 1a): the Piper voice of `wire/onboarding.rs`'s
//! `speak`, made one sentence at a time into sound and played through `aplay`, so that the sound can be cut at once.
//! All of it stays on the machine. Parts 1b (Kokoro) and 1c (a server of one's own) add another maker beside this one.

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use yantrik_aloud::{Sound, Voice};

const MODELS: &str = "/opt/yantrik/models/tts";

fn piper() -> Option<&'static yantrik_ml::PiperTTS> {
    static PIPER: OnceLock<Option<yantrik_ml::PiperTTS>> = OnceLock::new();
    PIPER.get_or_init(|| yantrik_ml::PiperTTS::from_dir(Path::new(MODELS)).ok()).as_ref()
}

fn has_output() -> bool {
    static OUT: OnceLock<bool> = OnceLock::new();
    *OUT.get_or_init(|| Command::new("aplay").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()))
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

#[derive(Default)]
pub struct PiperVoice {
    playing: Mutex<Option<Child>>,
}

impl Voice for PiperVoice {
    fn make(&self, sentence: &str) -> Result<Sound, String> {
        let piper = piper().ok_or("no voice is installed")?;
        let data = piper.synthesize_raw(sentence).map_err(|e| e.to_string())?;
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
        *self.playing.lock().unwrap_or_else(|e| e.into_inner()) = Some(child);
        loop {
            let mut slot = self.playing.lock().unwrap_or_else(|e| e.into_inner());
            let Some(child) = slot.as_mut() else { return }; // stop() took it
            if !live() {
                let _ = child.kill();
                let _ = child.wait();
                *slot = None;
                return;
            }
            if child.try_wait().ok().flatten().is_some() || child.try_wait().is_err() {
                *slot = None;
                return;
            }
            drop(slot);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop(&self) {
        if let Some(mut child) = self.playing.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
