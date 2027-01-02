//! What drawing costs, measured and printed; run by hand:
//! `cargo test -p yantrik-presentation --release what_drawing_costs -- --ignored --nocapture`.

use std::time::Instant;

use serde_json::json;
use slint::ComponentHandle as _;

use super::shots::six_slides;
use super::{act, press, started};
use crate::command::WindowAction;

/// The middle of `n` timings of one whole drawing of the window.
fn middle(app: &yantrik_testing::TestApp<crate::YPresent>, n: usize) -> f64 {
    let mut times: Vec<f64> = (0..n)
        .map(|_| {
            app.ui(|ui| {
                let from = Instant::now();
                let shot = ui.window().take_snapshot().unwrap();
                assert!(shot.width() > 0);
                from.elapsed().as_secs_f64() * 1000.0
            })
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

#[test]
#[ignore = "a measurement, not a check"]
fn what_drawing_costs() {
    for (w, h) in [(1280, 800), (1920, 1080)] {
        let app = started();
        app.ui(move |ui| ui.window().set_size(slint::PhysicalSize::new(w, h)));
        six_slides(&app);
        for theme in 0..5 {
            app.ui(move |ui| ui.invoke_set_theme(theme));
            super::settle(&app);
            act(&app, "go_to", json!({ "index": 2 })).unwrap();
            middle(&app, 3);
            let editor = middle(&app, 31);
            press(&app, WindowAction::TogglePresent);
            middle(&app, 3);
            let presenter = middle(&app, 31);
            press(&app, WindowAction::TogglePresent);
            let from = Instant::now();
            for i in 0..60 {
                act(&app, "go_to", json!({ "index": i % 6 })).unwrap();
                app.ui(|ui| ui.window().take_snapshot().unwrap().width());
            }
            let step = from.elapsed().as_secs_f64() * 1000.0 / 60.0;
            println!("{w}x{h} theme {theme}: editor {editor:.1} ms, presenter {presenter:.1} ms, a step and its drawing {step:.1} ms");
        }
    }
}
