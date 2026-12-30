//! The voice that is installed, behind `yantrik_aloud::Voice` (#2111, 1a): the Piper voice of `wire/onboarding.rs`'s
//! `speak`, made one sentence at a time into sound and played through `aplay`, so that the sound can be cut at once.
//! All of it stays on the machine. Part 1b's natural voice (Kokoro, in a sealed worker) is another maker beside this one, and
//! `aloud_natural` chooses between them once per answer; part 1c (a server of one's own) adds another.
//!
//! Both programs are kept: Piper's process while it makes a sentence, `aplay`'s while it plays one. A stop (Esc, a new question, the
//! lock, the end of the shell) ends both, so that the next answer never waits for an old sentence. The ending (`kill` and `wait`)
//! runs on a thread of its own, never on the one that drew the screen and asked for the quiet.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::aloud_kokoro::{Keeper, Outside, Speaker, Timing};
use crate::aloud_natural::{Ending, NaturalVoice};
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

/// Sinks that nobody hears: the capture sink that our own image makes (`yantrik_capture`, so that a machine with no card can listen), and
/// the dummy a sound server falls back to when it has no device (`auto_null`, anything called `null` or `dummy`).
fn is_virtual(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("yantrik_capture") || name.contains("null") || name.contains("dummy")
}

/// Whether the lines of `pactl list short sinks` (`id<TAB>name<TAB>driver<TAB>...`) name a sink that a person can hear.
fn has_a_real_sink(listing: &str) -> bool {
    listing.lines().filter_map(|line| line.split('\t').nth(1)).any(|name| !name.trim().is_empty() && !is_virtual(name))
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
    reader.join().is_ok_and(|text| has_a_real_sink(&text))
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

/// Whether a sound output was found by the last look, or a look is out. It never waits: it is asked on the thread that draws. Where a look
/// is out, the sentence goes into the queue, and the thread that makes the sound waits for the look ([`wait_for_output`]).
pub fn has_output() -> bool {
    OUTPUT.load(Ordering::SeqCst) || LOOKING.load(Ordering::SeqCst)
}

/// For the thread that makes the sound: the look that is out is waited for, a second at most, so that a sink that appeared since the last
/// look (a speaker that was just connected) is found before the first words of an answer are dropped. False when there is none.
fn wait_for_output(live: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(1200);
    while !OUTPUT.load(Ordering::SeqCst) && LOOKING.load(Ordering::SeqCst) && Instant::now() < until && live() {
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

/// The files that the natural voice needs, all read-only on the machine: the model and its voice, the runtime that the hearing worker
/// brings, the worker's own program and `espeak-ng`. Where one is missing nothing changes for anybody.
const NATURAL_FILES: [&str; 5] = [
    "/opt/yantrik/models/kokoro/model_uint8.onnx",
    "/opt/yantrik/models/kokoro/voices/af_heart.bin",
    "/opt/yantrik/lib/hearing/libonnxruntime.so",
    "/usr/lib/yantrik/yantrik-speaking",
    "/usr/bin/espeak-ng",
];

fn keeper() -> Arc<Keeper> {
    Keeper::new(
        Outside {
            start: Box::new(|ticket| yantrik_speaking::Worker::start(ticket).map(|w| Box::new(w) as Box<dyn Speaker>)),
            files: Box::new(|| NATURAL_FILES.iter().all(|f| Path::new(f).is_file())),
            memory: Box::new(crate::aloud_memory::now),
            // A lock that is asked for and not yet up counts, and so does Private mode: a load or a sentence ends then.
            allowed: Box::new(|| !crate::session_lock::lock_asked_or_up() && !crate::private_mode::is_on()),
            // The number, and no word: how many seconds of sound for each second of work.
            measured: Box::new(|speed| tracing::info!(speed, "natural voice: seconds of sound for each second of work")),
        },
        Timing::default(),
    )
}

fn piper_voice() -> Arc<PiperVoice> {
    static PIPER: OnceLock<Arc<PiperVoice>> = OnceLock::new();
    PIPER.get_or_init(Default::default).clone()
}

/// The one voice of the shell: the speaker and the end of the shell hold the same. Two makers, chosen once per answer.
pub fn voice() -> Arc<NaturalVoice<PiperVoice>> {
    static VOICE: OnceLock<Arc<NaturalVoice<PiperVoice>>> = OnceLock::new();
    VOICE.get_or_init(|| Arc::new(NaturalVoice::new(piper_voice(), keeper()))).clone()
}

/// The person presses to speak: the natural voice is loaded now, beside the ears, so that it is ready when the answer comes.
/// Nothing is loaded at sign-in, and nothing where it cannot be used.
pub fn prepare() {
    voice().keeper().prepare();
}

/// The name of the voice that speaks, as Settings says it: "Heart" (Kokoro) where it could be loaded now, else "Lessac" (Piper).
pub fn voice_name() -> &'static str {
    if voice().keeper().eligible() {
        "Heart"
    } else {
        "Lessac"
    }
}

/// Why Lessac reads where the natural voice could be used, in words for Settings: this computer makes too little sound for each second
/// of work. Empty otherwise.
pub fn voice_note() -> &'static str {
    if voice().keeper().too_slow() {
        crate::aloud_pick::TOO_SLOW
    } else {
        ""
    }
}

/// "Try it": the next sentence is said by the voice that Settings names, which is given time to load.
pub fn try_it() {
    voice().trying();
}

impl Ending for PiperVoice {
    fn end_all(&self, limit: Duration) {
        PiperVoice::end_all(self, limit)
    }
}

#[derive(Default)]
struct Programs {
    /// The shell is ending: no program is kept from now on, and one that was just started is ended where it stands.
    closing: bool,
    /// Piper, while it makes a sentence (its pipes are with the thread that makes).
    piper: Option<Child>,
    /// `aplay`, while it plays one.
    aplay: Option<Child>,
}

#[derive(Default)]
pub struct PiperVoice {
    programs: Mutex<Programs>,
    /// Held while a sentence is made: Piper has one place for its program.
    making: Mutex<()>,
}

impl PiperVoice {
    fn programs(&self) -> MutexGuard<'_, Programs> {
        self.programs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self) -> Vec<Child> {
        let mut kept = self.programs();
        [kept.piper.take(), kept.aplay.take()].into_iter().flatten().collect()
    }

    /// Starts a program and keeps it, under the same lock that `end_all` closes, so that nothing is left over: where the shell is ending
    /// none is started, and one that is started is in `programs` before the lock is let go, where a stop or the end finds it. Its pipes
    /// are handed back.
    fn start(&self, command: &mut Command, piper: bool) -> Result<(Option<ChildStdin>, Option<ChildStdout>), String> {
        let mut kept = self.programs();
        if kept.closing {
            return Err("the shell is ending".into());
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let pipes = (child.stdin.take(), child.stdout.take());
        *(if piper { &mut kept.piper } else { &mut kept.aplay }) = Some(child);
        Ok(pipes)
    }

    /// The shell ends: both programs are ended and waited for, for at most `limit` (never on the thread that draws). A stop that was
    /// asked a moment ago handed its programs to a thread already, so there may be none left to take: the endings that are under way
    /// are counted by the crate, and waited for.
    pub fn end_all(&self, limit: Duration) {
        self.programs().closing = true;
        end_in_background(self.take());
        wait_for_endings(limit);
    }

    /// One sentence through one program of Piper's, one at a time: a second start would overwrite the first's place, and its sound would
    /// be lost.
    fn run(&self, mut command: Command, sentence: &str, rate: u32, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        let _one = self.making.lock().unwrap_or_else(|e| e.into_inner());
        if !live() {
            return Err("stopped".into());
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let (stdin, stdout) = self.start(&mut command, true)?;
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
        Ok(Sound { data, rate })
    }
}

impl Voice for PiperVoice {
    fn make(&self, sentence: &str, live: &dyn Fn() -> bool) -> Result<Sound, String> {
        let piper = piper().ok_or("no voice is installed")?;
        if !live() {
            return Err("stopped".into());
        }
        if !wait_for_output(live) {
            return Err("no sound output".into());
        }
        self.run(piper.raw_command(), sentence, piper.sample_rate(), live)
    }

    fn play(&self, sound: &Sound, live: &dyn Fn() -> bool) {
        // A stop that came before the program began (while this sentence was made, or waited) is heard here.
        if !live() {
            return;
        }
        let mut command = Command::new("aplay"); // fixed-program: aplay
        command.args(["-r", &sound.rate.to_string(), "-f", "S16_LE", "-t", "raw", "-q", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        let Ok((stdin, _)) = self.start(&mut command, false) else { return };
        let data = sound.data.clone();
        // On a thread of its own: a pipe that is full must not hold up the stop.
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(&data);
            }
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_sink_is_no_sound_output_and_a_real_one_is() {
        // The capture sink that our own image makes, and the dummy that a sound server falls back to, are not outputs.
        assert!(!has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED\n"));
        assert!(!has_a_real_sink("0\tauto_null\tmodule-null-sink.c\ts16le 2ch 44100Hz\tIDLE\n"));
        assert!(!has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le\tIDLE\n1\tauto_null\tPipeWire\ts16le\tIDLE\n"));
        assert!(!has_a_real_sink("") && !has_a_real_sink("\n  \n"));
        // A sink that appears next to it is found.
        assert!(has_a_real_sink("0\tyantrik_capture\tPipeWire\ts16le\tIDLE\n47\talsa_output.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n"));
        assert!(has_a_real_sink("3\tbluez_output.AA_BB_CC.1\tPipeWire\ts16le 2ch 48000Hz\tIDLE\n"));
    }

    #[test]
    fn asking_for_the_output_never_waits_and_a_look_that_is_out_counts_as_one() {
        OUTPUT.store(false, Ordering::SeqCst);
        LOOKING.store(true, Ordering::SeqCst);
        let began = Instant::now();
        assert!(has_output(), "a look is out: the sentence goes into the queue, and the maker waits");
        assert!(began.elapsed() < Duration::from_millis(50), "{:?}", began.elapsed());
        LOOKING.store(false, Ordering::SeqCst);
        assert!(!has_output() && !wait_for_output(&|| true), "no look out, no output: nothing to wait for");
    }

    /// How many programs with this marker in their command line are alive (a reaped program has none).
    fn alive(marker: &str) -> usize {
        let cmdline = |e: std::fs::DirEntry| std::fs::read(e.path().join("cmdline")).ok().map(|b| String::from_utf8_lossy(&b).replace('\0', " "));
        std::fs::read_dir("/proc").map(|d| d.flatten().filter_map(cmdline).filter(|c| c.contains(marker)).count()).unwrap_or(0)
    }

    /// The program is started under the lock that the end closes: whichever comes first, nothing is left over. Before this, a program
    /// that was started just as the shell ended was left over in 4 of 600 runs, for Piper and for `aplay` each.
    #[test]
    fn a_program_started_as_the_shell_ends_is_never_left_over() {
        let marker = format!("31.{}", std::process::id());
        for n in 0..300 {
            let voice = Arc::new(PiperVoice::default());
            let (starter, ender) = (voice.clone(), voice.clone());
            let arg = marker.clone();
            let start = std::thread::spawn(move || {
                let mut command = Command::new("sleep"); // fixed-program: sleep
                command.arg(&arg).stdin(Stdio::piped()).stdout(Stdio::piped());
                starter.start(&mut command, n % 2 == 0).is_ok()
            });
            let end = std::thread::spawn(move || ender.end_all(Duration::from_secs(2)));
            let started = start.join().unwrap();
            end.join().unwrap();
            assert!(voice.take().is_empty() || started, "nothing is kept that was not started");
            end_in_background(voice.take());
            wait_for_endings(Duration::from_secs(2));
            assert_eq!(alive(&marker), 0, "run {n}: left over (started: {started})");
        }
    }

    /// Two sentences made at once by one Piper: each is made whole (a second start used to overwrite the first's place, and the first's
    /// sound was lost: in 12 of 12 runs with a worker that died at the second sentence something of the answer was missing).
    #[test]
    fn two_sentences_made_at_once_are_both_made_whole() {
        let voice = Arc::new(PiperVoice::default());
        let make = |text: &'static str| {
            let voice = voice.clone();
            std::thread::spawn(move || {
                let mut command = Command::new("sh"); // fixed-program: sh
                command.args(["-c", "sleep 0.15; cat"]); // a stand-in for Piper: the sentence comes back as its sound
                voice.run(command, text, 22_050, &|| true)
            })
        };
        let (one, two) = (make("One."), make("Two."));
        assert_eq!(one.join().unwrap().map(|s| s.data), Ok(b"One.".to_vec()));
        assert_eq!(two.join().unwrap().map(|s| s.data), Ok(b"Two.".to_vec()));
    }

    #[test]
    fn nothing_is_started_once_the_shell_has_ended() {
        let voice = PiperVoice::default();
        voice.end_all(Duration::from_secs(1));
        let mut command = Command::new("sleep"); // fixed-program: sleep
        command.arg("30");
        assert!(voice.start(&mut command, true).is_err() && voice.start(&mut command, false).is_err());
        assert!(voice.take().is_empty());
    }
}
