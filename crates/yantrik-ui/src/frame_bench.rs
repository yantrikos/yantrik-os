//! Per-frame render timing, for comparing Slint renderers (#1599). Off unless
//! `YANTRIK_FRAME_BENCH=1`.
//!
//! Slint's own `SLINT_DEBUG_PERFORMANCE=console` only reports a refresh rate, not per-frame
//! render time, so it cannot give median / 95th / worst. This uses a Slint rendering notifier
//! (BeforeRendering .. AfterRendering) and prints one summary line on SIGTERM / SIGINT:
//!
//! `frame-bench: count=N median_ms=M p95_ms=P worst_ms=W`
//!
//! SIGUSR1 clears the samples, so the script can open a measurement window (the activity) and
//! keep start-up and rest out of the numbers; SIGTERM / SIGINT print and exit. At setup it also
//! logs `frame-bench: graphics_api=...`, the API the renderer is really drawing with.
//!
//! WHAT IT COVERS: the CPU side of a frame, Slint's BeforeRendering..AfterRendering. It leaves
//! out the buffer swap and the GPU's own work, so on the GPU tier it reads lower than what a
//! person sees, and Skia vs FemtoVG is not compared on the work the GPU does.
//!
//! LIMITATION: Slint's software renderer (`winit-software`) does not support rendering
//! notifiers, so there this logs "unavailable" and prints no numbers. `skia-software` is not
//! known to support them either. Those rows need `SLINT_DEBUG_PERFORMANCE=console` read by hand
//! until a CPU-side timer is added.

use slint::ComponentHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn install(ui: &yantrik_ui_slint::App) {
    if std::env::var("YANTRIK_FRAME_BENCH").as_deref() != Ok("1") {
        return;
    }
    let samples: Arc<Mutex<Vec<Duration>>> = Arc::default();
    let clear = samples.clone();
    let start: Arc<Mutex<Option<Instant>>> = Arc::default();
    let (s, st) = (samples.clone(), start.clone());
    let res = ui.window().set_rendering_notifier(move |state, api| match state {
        // The graphics API the renderer is really drawing with, for the bench script to check
        // against the backend it asked for (Slint exposes no renderer name).
        slint::RenderingState::RenderingSetup => {
            eprintln!("frame-bench: graphics_api={:?}", api)
        }
        slint::RenderingState::BeforeRendering => *st.lock().unwrap() = Some(Instant::now()),
        slint::RenderingState::AfterRendering => {
            if let Some(t) = st.lock().unwrap().take() {
                s.lock().unwrap().push(t.elapsed());
            }
        }
        _ => {}
    });
    if let Err(e) = res {
        eprintln!("frame-bench: unavailable on this renderer ({e:?})");
    }
    std::thread::spawn(move || {
        use signal_hook::consts::{SIGINT, SIGTERM, SIGUSR1};
        let Ok(mut sigs) = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGUSR1]) else {
            return;
        };
        for sig in sigs.forever() {
            if sig == SIGUSR1 {
                clear.lock().unwrap().clear();
                continue;
            }
            let v = samples.lock().unwrap().clone();
            match summarize(&v) {
                None => eprintln!("frame-bench: count=0"),
                Some((median, p95, worst)) => {
                    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                    eprintln!(
                        "frame-bench: count={} median_ms={:.2} p95_ms={:.2} worst_ms={:.2}",
                        v.len(),
                        ms(median),
                        ms(p95),
                        ms(worst)
                    );
                }
            }
            // Skips Drop and session cleanup: acceptable for a bench, do not copy into the shell.
            std::process::exit(0);
        }
    });
}

/// (median, 95th percentile by nearest rank, worst); `None` for no samples.
pub fn summarize(samples: &[Duration]) -> Option<(Duration, Duration, Duration)> {
    if samples.is_empty() {
        return None;
    }
    let mut v = samples.to_vec();
    v.sort();
    let p95 = v[((v.len() * 95) / 100).min(v.len() - 1)];
    Some((v[v.len() / 2], p95, *v.last().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn no_samples_is_none() {
        assert_eq!(summarize(&[]), None);
    }

    #[test]
    fn one_sample_is_all_three() {
        assert_eq!(summarize(&[ms(7)]), Some((ms(7), ms(7), ms(7))));
    }

    #[test]
    fn two_samples() {
        assert_eq!(summarize(&[ms(9), ms(3)]), Some((ms(9), ms(9), ms(9))));
    }

    #[test]
    fn hundred_samples() {
        let v: Vec<Duration> = (1..=100).rev().map(ms).collect();
        // sorted 1..=100: index 50 -> 51, index 95 -> 96, last -> 100
        assert_eq!(summarize(&v), Some((ms(51), ms(96), ms(100))));
    }
}
