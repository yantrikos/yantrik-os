//! Sound as samples: silence taken off the ends, pieces joined with a pause, and 16-bit output.
use crate::wire::RATE;

/// The pause between two pieces of one sentence.
pub const PAUSE: usize = RATE as usize * 15 / 100;
/// At most this much silence is left at the start of a sound, and at its end (heard as slowness).
pub const LEAD: usize = RATE as usize * 80 / 1000;
pub const TAIL: usize = RATE as usize * 150 / 1000;
/// A sample below this is silence.
pub const QUIET: f32 = 0.01;

/// The sound without the silence past what may be left at each end. A sound of silence alone is nothing.
pub fn trim(samples: &[f32]) -> &[f32] {
    let loud = |x: &f32| x.abs() >= QUIET;
    let Some(first) = samples.iter().position(loud) else { return &[] };
    let last = samples.iter().rposition(loud).unwrap_or(first);
    let start = first.saturating_sub(LEAD);
    let end = (last + 1 + TAIL).min(samples.len());
    &samples[start..end]
}

/// The pieces of one sentence, one pause between each two.
pub fn join(pieces: Vec<Vec<f32>>) -> Vec<f32> {
    let mut out = Vec::with_capacity(pieces.iter().map(|p| p.len() + PAUSE).sum());
    for (n, piece) in pieces.into_iter().enumerate() {
        if n > 0 {
            out.resize(out.len() + PAUSE, 0.0);
        }
        out.extend(piece);
    }
    out
}

pub fn to_pcm16(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|x| {
            let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
            ((x * 32767.0) as i16).to_le_bytes()
        })
        .collect()
}
