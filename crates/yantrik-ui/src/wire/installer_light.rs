//! The install's wait as the person's name in light (#1989): the thread that draws it and hands it to the screen.
//!
//! Everything that decides anything is in `yantrik-install-light` and is tested there: the pace, the words, the picture, when
//! the light may be on (`gate`), how long it rests (`brake`), where its lines stand (`arrange`) and what colour the words are
//! (`ink`). This file only owns the wiring: a thread at the lowest priority, twelve pictures a second at most, never on the UI
//! thread; a picture the screen has not taken yet is skipped; and the plain progress is what the screen is until the first
//! picture is on it, and again as soon as the light stops (the thread ends or panics, no picture for 3 s, the machine is too
//! slow for it). One light at a time: what an older light says on the screen is ignored.

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yantrik_install_light::arrange::arrange;
use yantrik_install_light::brake::{pause, Brake};
use yantrik_install_light::gate::{enough_memory, Epoch, Lamp};
use yantrik_install_light::{size_for, Light, FRAMES_A_SECOND};

use crate::wire::motion;
use crate::{App, InstallArrangement, InstallLightState};

/// Which light is the newest.
static EPOCH: Epoch = Epoch::new();

thread_local! {
    /// The shell's timer for the light that is on: it puts it out when no new picture comes. Only while one is.
    static WATCH: RefCell<Option<crate::at_rest::Ticker>> = const { RefCell::new(None) };
}

/// What one install's light shares between the install, its thread and the shell's timer.
struct Shared {
    lamp: Mutex<Lamp>,
    origin: Instant,
}

impl Shared {
    fn now(&self) -> f32 {
        self.origin.elapsed().as_secs_f32()
    }

    fn lamp(&self) -> std::sync::MutexGuard<'_, Lamp> {
        // A thread that panicked with the lamp in its hand left it as it was: that is a lamp to read.
        self.lamp.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What the install tells the light: how far it is, and that it failed. Each is for its own light: an old install's cannot
/// change a newer one's.
#[derive(Clone)]
pub(super) struct Writing {
    percent: Arc<AtomicI32>,
    failed: Arc<AtomicBool>,
    /// The light is over for this install (the shell's timer put it out).
    quit: Arc<AtomicBool>,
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

/// The plain progress: the light is off, its picture let go.
fn plain(ui: &App) {
    let state = ui.global::<InstallLightState>();
    state.set_on(false);
    state.set_picture(Image::default());
    state.set_whole(false);
    state.set_done(false);
    state.set_tail("".into());
}

/// Begin the light for `name`. Called on the UI thread, when Install is pressed. The screen is the plain progress until the
/// light's first picture is on it, and stays so when the light cannot start or is not wanted (little memory) and the install
/// goes on.
pub(super) fn start(ui: &App, name: &str) -> Writing {
    let writing = Writing { percent: Arc::new(AtomicI32::new(0)), failed: Arc::new(AtomicBool::new(false)), quit: Arc::new(AtomicBool::new(false)) };
    // One light, one number: from here an older light can change nothing.
    let id = EPOCH.begin();
    let state = ui.global::<InstallLightState>();
    state.on_arrange(|h, title, words| {
        let at = arrange(h, title, words);
        InstallArrangement { title_y: at.title_y, shift: at.shift }
    });
    plain(ui);
    state.set_title_opacity(1.0);
    WATCH.with(|w| w.borrow_mut().take());
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok();
    if !enough_memory(meminfo.as_deref()) {
        tracing::info!("Installer: little memory is free; the plain progress is shown, with no light");
        writing.quit.store(true, Ordering::Relaxed);
        return writing;
    }
    let size = ui.window().size();
    let (w, h) = size_for(size.width, size.height);
    let reduced = motion::read(&motion::state_path());
    let shared = Arc::new(Shared { lamp: Mutex::new(Lamp::new()), origin: Instant::now() });
    let (weak, name, mine, theirs) = (ui.as_weak(), name.to_string(), writing.clone(), shared.clone());
    let spawned = std::thread::Builder::new().name("yos-install-light".into()).spawn(move || run(weak, &name, (w, h), reduced, &mine, &theirs, id));
    match spawned {
        Ok(_) => watch(ui, id, &writing, &shared),
        Err(e) => {
            tracing::warn!(error = %e, "Installer: the light could not start; the plain progress is shown");
            writing.quit.store(true, Ordering::Relaxed);
        }
    }
    writing
}

/// The shell's own timer, once a second while the light is on: no new picture for 3 s puts it out.
fn watch(ui: &App, id: u64, writing: &Writing, shared: &Arc<Shared>) {
    let (weak, quit, shared) = (ui.as_weak(), writing.quit.clone(), shared.clone());
    let ticker = crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), Duration::from_secs(1), move || {
        if !EPOCH.is_current(id) {
            return false;
        }
        let mut lamp = shared.lamp();
        let was = lamp.is_on();
        let on = lamp.tick(shared.now());
        if was && !on {
            tracing::warn!("Installer: no new picture for 3 s; the plain progress is back for this install");
            quit.store(true, Ordering::Relaxed);
            if let Some(ui) = weak.upgrade() {
                plain(&ui);
            }
        }
        // Over when it was put out, or when its thread has ended with the name whole.
        !(lamp.is_dead() || lamp.is_finished())
    });
    ticker.wake();
    WATCH.with(|w| *w.borrow_mut() = Some(ticker));
}

/// The thread's last word, said on the UI thread whatever the way out: a panic too.
struct Guard {
    weak: slint::Weak<App>,
    shared: Arc<Shared>,
    id: u64,
    /// It ended because the name is whole, or because it was told to: not because something went wrong.
    well: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let (weak, shared, id, well) = (self.weak.clone(), self.shared.clone(), self.id, self.well);
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if !EPOCH.is_current(id) {
                return;
            }
            if well {
                shared.lamp().finish();
            } else {
                shared.lamp().put_out();
                if let Some(ui) = weak.upgrade() {
                    plain(&ui);
                }
            }
        });
    }
}

/// The lowest priority there is, for this thread alone: the install's own work comes first.
fn lowest_priority() {
    // SAFETY: setpriority on this thread's own id, with no pointers.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 19);
    }
}

fn run(weak: slint::Weak<App>, name: &str, (w, h): (usize, usize), reduced: bool, from: &Writing, shared: &Arc<Shared>, id: u64) {
    let mut guard = Guard { weak: weak.clone(), shared: shared.clone(), id, well: false };
    lowest_priority();
    // The shape of the name may take seconds on a cold font cache: the screen is the plain progress until a picture is ready.
    let mut light = Light::new(name, w, h, reduced);
    if !light.has_name() {
        tracing::info!("Installer: no name in light for this name; the band of dust and the line only");
    }
    // A picture the screen has not taken yet: the next one is skipped, so the UI thread is never behind.
    let waiting = Arc::new(AtomicBool::new(false));
    let every = Duration::from_secs_f32(1.0 / FRAMES_A_SECOND).as_secs_f32();
    let mut brake = Brake::new();
    let mut last = Instant::now();
    loop {
        if from.quit.load(Ordering::Relaxed) || !EPOCH.is_current(id) {
            guard.well = true;
            return;
        }
        if waiting.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let began = Instant::now();
        let dt = began.duration_since(last).as_secs_f32();
        last = began;
        let failed = from.failed.load(Ordering::Relaxed);
        let rgba = light.frame(dt, from.percent.load(Ordering::Relaxed), failed);
        let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w as u32, h as u32);
        let (tail, spoken) = (light.tail(), light.spoken().to_string());
        let (whole, done, opacity) = (light.whole(), light.done(), light.title_opacity());
        // The thread ends when the name is whole (the Installed screen waits for that) or the light is back to dust.
        let finished = whole || light.dust();
        let (flag, weak, shared, picture_of) = (waiting.clone(), weak.clone(), shared.clone(), id);
        flag.store(true, Ordering::Release);
        let posted = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if EPOCH.is_current(picture_of) {
                if let Some(ui) = weak.upgrade() {
                    // On only once the first picture is here, and only while the lamp says so.
                    let on = shared.lamp().picture(shared.now());
                    if on && finished && failed {
                        shared.lamp().put_out();
                        plain(&ui);
                    } else if on {
                        let state = ui.global::<InstallLightState>();
                        state.set_picture(Image::from_rgba8(pixels));
                        state.set_tail(tail.into());
                        state.set_spoken(spoken.into());
                        state.set_title_opacity(opacity);
                        state.set_whole(whole);
                        state.set_done(done);
                        state.set_on(true);
                    }
                }
            }
            flag.store(false, Ordering::Release);
        });
        if posted.is_err() || finished {
            guard.well = true;
            return;
        }
        let took = began.elapsed().as_secs_f32();
        let verdict = brake.after(0.0, took);
        if verdict.give_up {
            tracing::warn!("Installer: ten pictures in a row took over a quarter of a second; the plain progress is shown for this install");
            return;
        }
        std::thread::sleep(Duration::from_secs_f32(pause(took, every)));
    }
}
