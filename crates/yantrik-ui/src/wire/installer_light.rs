//! The install's wait as the person's name in light (#1989): the thread that draws it and hands it to the screen.
//!
//! Everything that decides anything is in `yantrik-install-light` (the pace, the words, the picture) and is tested there;
//! this file only owns the thread: twelve pictures a second, never on the UI thread, a picture the screen has not taken
//! yet is skipped, and the thread ends when the name stands whole and the swell is over or the error has taken the light back to dust.

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yantrik_install_light::{size_for, Light, FRAMES_A_SECOND};

use crate::wire::motion;
use crate::{App, InstallLightState};

/// What the install tells the light: how far it is, and that it failed.
#[derive(Clone)]
pub(super) struct Writing {
    percent: Arc<AtomicI32>,
    failed: Arc<AtomicBool>,
}

impl Writing {
    /// The installer's own percentage. Never goes back.
    pub fn progress(&self, percent: i32) {
        self.percent.fetch_max(percent, Ordering::Relaxed);
    }

    /// An error: the light goes back to dust, and the screen shows the message as it always did.
    pub fn fail(&self) {
        self.failed.store(true, Ordering::Relaxed);
    }
}

/// Begin the light for `name`. Called on the UI thread, when Install is pressed. If the thread cannot start the screen stays
/// the plain one (`install-light-on` is not set) and the install goes on.
pub(super) fn start(ui: &App, name: &str) -> Writing {
    let writing = Writing { percent: Arc::new(AtomicI32::new(0)), failed: Arc::new(AtomicBool::new(false)) };
    let size = ui.window().size();
    let (w, h) = size_for(size.width, size.height);
    let reduced = motion::read(&motion::state_path());
    let (weak, name, mine) = (ui.as_weak(), name.to_string(), writing.clone());
    let spawned = std::thread::Builder::new().name("yos-install-light".into()).spawn(move || run(weak, &name, (w, h), reduced, &mine));
    match spawned {
        Ok(_) => {
            let state = ui.global::<InstallLightState>();
            state.set_title(yantrik_install_light::pace::TITLE.into());
            state.set_whole(false);
            state.set_title_opacity(1.0);
            state.set_on(true);
        }
        Err(e) => tracing::warn!(error = %e, "Installer: the light could not start; the plain progress is shown"),
    }
    writing
}

fn run(weak: slint::Weak<App>, name: &str, (w, h): (usize, usize), reduced: bool, from: &Writing) {
    let mut light = Light::new(name, w, h, reduced);
    if !light.has_name() {
        tracing::info!("Installer: no name in light for this name; the band of dust and the line only");
    }
    // A picture the screen has not taken yet: the next one is skipped, so the UI thread is never behind.
    let waiting = Arc::new(AtomicBool::new(false));
    let every = Duration::from_secs_f32(1.0 / FRAMES_A_SECOND);
    let (mut last, mut next) = (Instant::now(), Instant::now());
    loop {
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        next = Instant::now() + every;
        if waiting.load(Ordering::Acquire) {
            continue;
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32();
        last = now;
        let failed = from.failed.load(Ordering::Relaxed);
        let rgba = light.frame(dt, from.percent.load(Ordering::Relaxed), failed);
        let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w as u32, h as u32);
        let (title, line, spoken) = (light.title().to_string(), light.line(), light.spoken().to_string());
        let (whole, opacity) = (light.whole(), light.title_opacity());
        // The thread ends when the name is whole (the Installed screen waits for that) or the light is back to dust.
        let (finished, flag, weak) = (whole || light.dust(), waiting.clone(), weak.clone());
        flag.store(true, Ordering::Release);
        let posted = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = weak.upgrade() {
                let state = ui.global::<InstallLightState>();
                state.set_picture(Image::from_rgba8(pixels));
                state.set_title(title.into());
                state.set_line(line.into());
                state.set_spoken(spoken.into());
                state.set_title_opacity(opacity);
                state.set_whole(whole);
                if finished && failed {
                    state.set_on(false);
                }
            }
            flag.store(false, Ordering::Release);
        });
        if posted.is_err() || finished {
            break;
        }
    }
}
