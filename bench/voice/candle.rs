//! Local CPU worker. Little-endian byte length + mono 16 kHz s16, no audio files.
use std::io::{self, Read, Write};
use std::path::Path;
use yantrik_ml::CandleWhisper;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args().nth(1).ok_or("model directory required")?;
    let model = CandleWhisper::from_dir(Path::new(&dir))?;
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    writeln!(out, "ready")?;
    out.flush()?;
    let mut size = [0; 4];
    while input.read_exact(&mut size).is_ok() {
        let n = u32::from_le_bytes(size) as usize;
        if n == 0 || n > 30 * 32_000 || n % 2 != 0 {
            return Err("bad PCM length".into());
        }
        let mut bytes = vec![0; n];
        input.read_exact(&mut bytes)?;
        let samples: Vec<_> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.)
            .collect();
        let result = model.transcribe_with_progress(&samples, |prefix| {
            writeln!(out, "p {}", prefix.replace(['\r', '\n'], " ")).is_ok() && out.flush().is_ok()
        })?;
        writeln!(out, "f {}", result.text.replace(['\r', '\n'], " "))?;
        out.flush()?;
    }
    Ok(())
}
