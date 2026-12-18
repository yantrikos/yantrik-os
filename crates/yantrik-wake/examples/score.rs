//! Isolated scorer. No device, network, transcript, shell connection or audio file.
//! Read mono signed PCM16LE. --frames emits the log odds to the calibration tool.
//! The default prints only detection counts, time offsets and aggregate cost.
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use yantrik_wake::{Detector, THRESHOLD};

fn main() -> std::io::Result<()> {
    let rate = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("sample rate in Hz");
    let frames = std::env::args().nth(2).as_deref() == Some("--frames");
    let mut detector = Detector::new(rate).expect("sample rate must be 16000..192000");
    let mut block = [0u8; 1024];
    let mut audio = std::io::stdin().lock();
    let mut scores = std::io::BufWriter::new(std::io::stdout().lock());
    let mut samples = 0u64;
    let mut cost = Duration::ZERO;
    let mut next = 0;
    let mut hits = 0;
    let mut extra = 0;
    loop {
        let n = audio.read(&mut block[extra..])?;
        if n == 0 {
            break;
        }
        let start = Instant::now();
        let len = n + extra;
        for bytes in block[..len].chunks_exact(2) {
            let x = i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32768.;
            samples += 1;
            if let Some(score) = detector.sample(x) {
                if frames {
                    scores.write_all(&score.to_le_bytes())?;
                }
                if score >= THRESHOLD && samples >= next {
                    hits += 1;
                    next = samples + 2 * u64::from(rate);
                    if !frames {
                        eprintln!("Wake {hits} at {:.2} s", samples as f64 / f64::from(rate));
                    }
                }
            }
        }
        extra = len % 2;
        block[0] = block[len - 1];
        cost += start.elapsed();
    }
    if samples == 0 || extra != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "expected PCM16LE",
        ));
    }
    let seconds = samples as f64 / f64::from(rate);
    eprintln!(
        "{seconds:.2} s, {hits} hits, {:.3} hits/h, {:.3}% detector time/audio",
        hits as f64 * 3600. / seconds,
        100. * cost.as_secs_f64() / seconds
    );
    scores.flush()
}
