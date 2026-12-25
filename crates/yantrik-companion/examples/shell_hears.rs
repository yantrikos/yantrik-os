//! What the shell's own detector makes of a recording (#1945, round 3): prints `quiet_before_ms TAB speech_at_end`
//! for a raw little-endian f32 mono 16 kHz file, read in the 100 ms frames the shell reads the microphone in, as a
//! held press (every frame kept). `-` for the first field when the detector heard no speech.
//! Used by `tests/voice/collect_transcripts.sh`, so the table shows what the shell does with each recording.
//!
//!     cargo run -q -p yantrik-companion --example shell_hears -- in.f32
use yantrik_companion::config::VoiceConfig;
use yantrik_companion::voice::Utterance;
use yantrik_say::capture::Keep;

fn main() {
    let path = std::env::args().nth(1).expect("usage: shell_hears IN.f32");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let samples: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let config = VoiceConfig::default();
    let mut u = Utterance::keeping(config.silence_threshold, config.silence_duration_ms, Keep::All);
    for frame in samples.chunks_exact(1600) {
        u.push(frame);
    }
    match u.quiet_before_ms() {
        Some(ms) => print!("{ms}"),
        None => print!("-"),
    }
    println!("\t{}", u32::from(u.speech_at_end()));
}
