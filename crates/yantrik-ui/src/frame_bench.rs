//! Per-frame render timing, for comparing Slint renderers (#1599). Off unless
//! `YANTRIK_FRAME_BENCH=1`.
//!
//! Slint's own `SLINT_DEBUG_PERFORMANCE=console` only reports a refresh rate, not per-frame
//! render time, so it cannot give median / 95th / worst. This uses a Slint rendering notifier
//! (BeforeRendering .. AfterRendering) and prints one summary line on SIGTERM / SIGINT:
//!
//! `frame-bench: count=N median_ms=M p95_ms=P worst_ms=W`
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
    let start: Arc<Mutex<Option<Instant>>> = Arc::default();
    let (s, st) = (samples.clone(), start.clone());
    let res = ui.window().set_rendering_notifier(move |state, _api| match state {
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
        use signal_hook::consts::{SIGINT, SIGTERM};
        let Ok(mut sigs) = signal_hook::iterator::Signals::new([SIGINT, SIGTERM]) else {
            return;
        };
        if sigs.forever().next().is_some() {
            let mut v = samples.lock().unwrap().clone();
            v.sort();
            if v.is_empty() {
                eprintln!("frame-bench: count=0");
            } else {
                let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                let p95 = v[((v.len() * 95) / 100).min(v.len() - 1)];
                eprintln!(
                    "frame-bench: count={} median_ms={:.2} p95_ms={:.2} worst_ms={:.2}",
                    v.len(),
                    ms(v[v.len() / 2]),
                    ms(p95),
                    ms(*v.last().unwrap())
                );
            }
            std::process::exit(0);
        }
    });
}
