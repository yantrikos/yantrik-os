//! The install's wait as the person's name in light (#1989): the thread that draws it and hands it to the screen.
//!
//! Everything that decides anything is in `yantrik-install-light` and is tested there: the pace, the words, the picture, when
//! the light may be on (`gate`), the loop of the thread with what it draws, sends and how long it rests (`drive`, `brake`),
//! where its lines stand (`arrange`) and what colour the words are (`ink`). This file only owns the wiring: the clocks (the
//! wall's and the thread's own processor time), the sleep, the screen and its flags, which it lends the loop as an `Env`. A
//! thread at nice 5 (the name is shaped at the normal priority), twelve pictures a second at most, never on the UI thread; the
//! screen says when a picture has been painted and how long that took, and the thread rests three times the light's and the
//! screen's time together; and the plain progress is what the screen is until the first picture is on it, and again as soon as
//! the light stops (the thread ends or panics, no picture for 3 s after its rest, shaping that hangs for 20 s, the machine is
//! too slow for it, no name that can be written). One light at a time: what an older light says on the screen is ignored.

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yantrik_install_light::arrange::arrange;
use yantrik_install_light::brake::{NICE, SHAPING_NICE};
use yantrik_install_light::drive::{drive, End, Env, Shot};
use yantrik_install_light::gate::{enough_memory, Epoch, Lamp};
use yantrik_install_light::{size_for, Light};

use crate::wire::motion;
use crate::{App, InstallArrangement, InstallLightState};

/// Which light is the newest.
static EPOCH: Epoch = Epoch::new();

thread_local! {
    /// The shell's timer for the light that is on: it puts it out when no new picture comes. Only while one is.
    static WATCH: RefCell<Option<crate::at_rest::Ticker>> = const { RefCell::new(None) };
    /// The light that is on, for the window's rendering notifier (which can be set once).
    static PAINTING: RefCell<Option<Arc<Shared>>> = const { RefCell::new(None) };
    /// Whether the window's rendering notifier could be set: `None` before the first try.
    static NOTIFIER: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// What one install's light shares between the install, its thread and the shell's timer.
struct Shared {
    lamp: Mutex<Lamp>,
    origin: Instant,
    screen: Screen,
    /// The screen says when it has painted: otherwise the cost is the UI thread's turn that set the picture.
    painted_is_told: bool,
}

/// What the UI thread tells the light thread about the last picture: that it is not painted yet, and what it cost.
#[derive(Default)]
struct Screen {
    /// A picture was sent and has not been painted.
    waiting: AtomicBool,
    /// The picture is set: the next frame the window renders is its.
    armed: AtomicBool,
    /// Microseconds the UI thread spent so far on the picture (setting it, then rendering it); 0: not told.
    cost_us: AtomicU64,
    before: Mutex<Option<Instant>>,
}

impl Screen {
    /// The window's rendering notifier: the frame after a picture was set is the one that paints it.
    fn noted(&self, state: slint::RenderingState) {
        if !self.armed.load(Ordering::Acquire) {
            return;
        }
        let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
        match state {
            slint::RenderingState::BeforeRendering => *before = Some(Instant::now()),
            slint::RenderingState::AfterRendering => {
                if let Some(at) = before.take() {
                    self.cost_us.fetch_add(at.elapsed().as_micros().max(1) as u64, Ordering::AcqRel);
                    self.armed.store(false, Ordering::Release);
                    self.waiting.store(false, Ordering::Release);
                }
            }
            _ => {}
        }
    }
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
    let painted_is_told = NOTIFIER.with(|n| match n.get() {
        Some(told) => told,
        None => {
            let told = ui.window().set_rendering_notifier(|state, _| PAINTING.with(|p| if let Some(shared) = p.borrow().as_ref() { shared.screen.noted(state) })).is_ok();
            n.set(Some(told));
            told
        }
    });
    let shared = Arc::new(Shared { lamp: Mutex::new(Lamp::new()), origin: Instant::now(), screen: Screen::default(), painted_is_told });
    PAINTING.with(|p| *p.borrow_mut() = Some(shared.clone()));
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

/// The shell's own timer, once a second while the light is on or shaping: no new picture for 3 s after the thread's rest, or no
/// first picture in 20 s, puts it out, and the timer ends.
fn watch(ui: &App, id: u64, writing: &Writing, shared: &Arc<Shared>) {
    let (weak, quit, shared) = (ui.as_weak(), writing.quit.clone(), shared.clone());
    let ticker = crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), Duration::from_secs(1), move || {
        if !EPOCH.is_current(id) {
            return false;
        }
        let mut lamp = shared.lamp();
        let was = lamp.is_dead();
        lamp.tick(shared.now());
        if !was && lamp.is_dead() {
            tracing::warn!("Installer: no new picture for 3 s after the rest, or no first picture in 20 s; the plain progress is back for this install");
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

/// This thread's nice: the install's own work comes first.
fn set_nice(nice: i32) {
    // SAFETY: setpriority on this thread's own id, with no pointers.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, nice);
    }
}

/// The processor time this thread has used, seconds.
fn thread_cpu() -> f64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the one timespec it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut at) };
    at.tv_sec as f64 + at.tv_nsec as f64 * 1e-9
}

/// What the loop in `yantrik-install-light` is lent: this thread's clocks and sleep, the install's flags and the screen.
struct Thread {
    weak: slint::Weak<App>,
    from: Writing,
    shared: Arc<Shared>,
    id: u64,
    size: (usize, usize),
    cpu_at_start: f64,
    sent_at: Option<Instant>,
}

impl Env for Thread {
    fn wall(&self) -> f32 {
        self.shared.now()
    }

    fn cpu(&self) -> f32 {
        (thread_cpu() - self.cpu_at_start) as f32
    }

    fn sleep(&mut self, secs: f32) {
        std::thread::sleep(Duration::from_secs_f32(secs.max(0.0)));
    }

    fn stop(&self) -> bool {
        self.from.quit.load(Ordering::Relaxed) || !EPOCH.is_current(self.id)
    }

    fn percent(&self) -> i32 {
        self.from.percent.load(Ordering::Relaxed)
    }

    fn failed(&self) -> bool {
        self.from.failed.load(Ordering::Relaxed)
    }

    fn pending(&mut self) -> bool {
        let waiting = self.shared.screen.waiting.load(Ordering::Acquire);
        // A window that is not painting (hidden) does not keep the light for ever: after 2 s the cost is not told.
        if waiting && self.sent_at.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
            self.shared.screen.waiting.store(false, Ordering::Release);
            return false;
        }
        waiting
    }

    fn show(&mut self, shot: &Shot) -> bool {
        let (w, h) = self.size;
        let pixels = shot.pixels.map(|p| SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(p, w as u32, h as u32));
        let (words, failed, finished) = (shot.words.clone(), shot.failed, shot.finished);
        let (weak, shared, id) = (self.weak.clone(), self.shared.clone(), self.id);
        self.sent_at = Some(Instant::now());
        self.shared.screen.waiting.store(true, Ordering::Release);
        self.shared.lamp().posted(self.shared.now());
        crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let began = Instant::now();
            let mut armed = false;
            if EPOCH.is_current(id) {
                if let Some(ui) = weak.upgrade() {
                    // On only once the first picture is here, and only while the lamp says so.
                    let on = shared.lamp().picture(shared.now());
                    if on && finished && failed {
                        shared.lamp().put_out();
                        plain(&ui);
                    } else if on {
                        let state = ui.global::<InstallLightState>();
                        armed = pixels.is_some() && shared.painted_is_told;
                        if let Some(pixels) = pixels {
                            state.set_picture(Image::from_rgba8(pixels));
                        }
                        state.set_tail(words.tail.into());
                        state.set_spoken(words.spoken.into());
                        state.set_title_opacity(words.opacity);
                        state.set_whole(words.whole);
                        state.set_done(words.done);
                        state.set_on(true);
                    }
                }
            }
            let screen = &shared.screen;
            screen.cost_us.store(began.elapsed().as_micros().max(1) as u64, Ordering::Release);
            if armed {
                // The window's next frame is this picture's: its notifier adds the cost of painting and says it is done.
                screen.armed.store(true, Ordering::Release);
            } else if crate::timer_census::post(concat!(file!(), ":", line!()), {
                let shared = shared.clone();
                move || shared.screen.waiting.store(false, Ordering::Release)
            })
            .is_err()
            {
                screen.waiting.store(false, Ordering::Release);
            }
        })
        .is_ok()
    }

    fn paint(&mut self) -> Option<f32> {
        let us = self.shared.screen.cost_us.swap(0, Ordering::AcqRel);
        (us > 0).then(|| us as f32 * 1e-6)
    }

    fn resting(&mut self, until: f32) {
        self.shared.lamp().resting(until);
    }
}

fn run(weak: slint::Weak<App>, name: &str, size: (usize, usize), reduced: bool, from: &Writing, shared: &Arc<Shared>, id: u64) {
    let mut guard = Guard { weak: weak.clone(), shared: shared.clone(), id, well: false };
    // The shape of the name may take seconds on a cold font cache: the screen is the plain progress until a picture is ready,
    // and it is shaped at the normal priority, since no picture is in anybody's way yet. The drawing is at nice 5.
    set_nice(SHAPING_NICE);
    let mut light = Light::new(name, size.0, size.1, reduced);
    set_nice(NICE);
    let mut env = Thread { weak, from: from.clone(), shared: shared.clone(), id, size, cpu_at_start: thread_cpu(), sent_at: None };
    match drive(&mut light, &mut env) {
        // The name is whole, the light was told to end, or the screen is gone: nothing went wrong.
        End::Whole | End::Told | End::Gone => guard.well = true,
        End::GaveUp => tracing::warn!("Installer: ten pictures in a row took over a quarter of a second of the light's own time; the plain progress is shown for this install"),
        End::NoName => tracing::info!("Installer: no name can be written in light, not even its first word; the plain progress is shown"),
    }
}
