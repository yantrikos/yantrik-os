//! The runner: the lifecycle every app gets, in a fixed order
//! (design/app-framework-2026-10-21.md, §2.2). An app's `main` is
//! `yantrik_app::run::<MyApp>()` and nothing else.

use std::cell::RefCell;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::app::{App, Boot, Event, Startup, WindowId};
use crate::cx::{Core, Cx, Inbound, Parts};
use crate::instance::Held;
use crate::intents::{self, Intents};
use crate::jobs::Threads;
use crate::paths::Paths;
use crate::persist::Threaded;
use crate::present::Presented;
use crate::timers::SlintTimers;
use crate::watch::Watch;
use crate::window::Window;
use crate::{boot, instance, launch, problems, theme};

/// How long shutdown waits for the job pool before exiting without it.
pub const GRACE: Duration = Duration::from_secs(2);
/// The job pool: threads running at once, and jobs that may wait for one.
const JOB_THREADS: usize = 4;
const JOBS_WAITING: usize = 64;

thread_local! {
    /// How the wake reaches the core: a closure installed on the UI thread, so the wake itself
    /// captures nothing and is `Send`.
    static DRAIN: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

/// The first window of a start, made once for the runner and for the test harness. A service
/// start makes none: a window made before the event loop runs is not created by the windowing
/// system until the loop next idles, so the person's arrival makes it, in the loop
/// (`Core::make_primary_if_none`, which uses [`made_window`]).
pub fn first_window<A: App>(boot: &Boot<A::Settings>, theme: &theme::ThemeSettings) -> Result<Option<A::Ui>, String> {
    if boot.service {
        return Ok(None);
    }
    made_window::<A>(theme).map(Some)
}

/// A window of the app, themed and given its chrome: what a person's start shows first and what
/// their arrival at a service start makes.
pub(crate) fn made_window<A: App>(theme: &theme::ThemeSettings) -> Result<A::Ui, String> {
    let ui = A::Ui::make().map_err(|e| e.to_string())?;
    // After the window is made (there is no platform to keep the id before that) and before it
    // is shown (the compositor is told the id when the surface is created): boot::name_windows.
    boot::name_windows(A::ID);
    ui.apply_theme(theme);
    ui.connect_chrome();
    Ok(ui)
}

/// Binds the first window with `App::wire`, when there is one (a service start has none yet).
pub fn wire_first_window<A: App>(core: &Rc<Core<A>>) {
    if core.primary().is_some() {
        A::wire(&Cx::new(core.clone()));
    }
}

pub(crate) fn drain_on_ui_thread() {
    DRAIN.with(|cell| {
        if let Some(drain) = cell.borrow().as_ref() {
            drain();
        }
    });
}

/// What the runner says to a start drawn for a Mind (or, for the desk, drawn for the person), or
/// `None` when it may go on: the one check `run` makes, so a test can ask it of a boot.
pub fn start_refusal<A: App>(boot: &Boot<A::Settings>) -> Option<String> {
    crate::service::start_refusal_for(A::ID, boot.for_mind, A::ON_MINDS_DISPLAY, A::MIND_WINDOWS, boot.paths.profile())
}

/// Runs the app to its end. The exit code says how it ended: 0 for a close, a display that went
/// away or a launch handed to a running copy, 1 for a failure, with a problem record.
pub fn run<A: App>() -> ExitCode {
    // First thing, before anything this app starts could inherit the line to the shell the shell
    // handed down at spawn (`shell_channel`): it is kept close-on-exec and its number is closed.
    #[cfg(unix)]
    yantrik_ipc_transport::shell_channel::adopt();
    boot::init_tracing_for(A::ID, Some(boot::crate_of::<A>()));
    boot::choose_backend();
    let paths = Paths::for_app(A::ID);
    // Every record from here on, a panic's included, goes where this run's other files go.
    problems::set_dir(paths.problems_dir());
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    // The launch is parsed before the claim: a command line this app does not take is said and
    // refused here, whichever copy would have run it. Opening the settings and drafts writes
    // nothing a copy that hands over would regret: the one write, settings brought across from
    // the old shared place (`settings::former`), is made only while the app's own file is
    // missing, from the same old file, so two copies make the same.
    let (mut boot, store) = match Boot::<A::Settings>::open(
        paths.clone(),
        args,
        yantrik_mind::live(),
        crate::services::Services::live(),
    ) {
        Ok(opened) => opened,
        Err(e) => return startup_failed(A::ID, "launch", &e.sentence),
    };
    // An app that kept a see-through window starts on a renderer that can draw one (#1578):
    // still before any window exists.
    // The framework's own see-through setting (#1660) asks the same, for every app.
    crate::see_through::note_session();
    boot::choose_alpha_backend(
        A::wants_alpha_window(&boot.settings)
            || crate::see_through::wants_alpha(crate::see_through::State::for_boot::<A>(&boot).percent()),
    );
    // The intents are declared, not read from the model, so a deep link's intent is admitted
    // before the claim: a link this app cannot take is refused here, bothering no running copy.
    let mut table = Intents::new();
    A::intents(&mut table);
    if let Some(intent) = boot.launch.intent.take() {
        match intents::admit(&table.specs(), intent, false) {
            Ok(admitted) => boot.launch.intent = Some(admitted),
            Err(why) => return startup_failed(A::ID, "launch", &why),
        }
    }

    // A launch drawn for a Mind never becomes the instance or a window: the instance is always on
    // the person's display (#978). An agent reaches the app through the service start instead.
    let service = boot.service;
    if let Some(said) = start_refusal::<A>(&boot) {
        tracing::warn!(app = A::ID, "the start was refused");
        eprintln!("{said}");
        return ExitCode::from(1);
    }
    // One instance per app and profile: a second launch hands what it was asked to open to the
    // running copy, which shows its window, and exits.
    let instance = paths.instance_name();
    // What the running copy did not answer, kept for the end: a copy that is alive and silent
    // twice has lost the launch, and the person hears so rather than nothing.
    let unanswered = std::cell::RefCell::new(None::<String>);
    let claimed = instance::claim_or_hand_over(&instance, |_| {
        if service {
            // The shell started this copy on demand and another copy is running already: it is
            // the instance, and nothing is asked of it from here (no window is raised).
            tracing::info!(app = A::ID, "a service start found the app running; nothing to start");
            return Held::HandedOver;
        }
        match launch::hand_over(&instance, &boot.launch) {
            Presented::Unanswered(why) => {
                tracing::warn!(app = A::ID, kind = yantrik_ipc_transport::service_kind(&why), "the running copy did not answer the hand-over");
                *unanswered.borrow_mut() = Presented::Unanswered(why).sentence(A::ID);
                Held::OwnerGone
            }
            answered => {
                match answered.sentence(A::ID) {
                    None => tracing::info!(app = A::ID, "Already running; handed the launch to it"),
                    Some(said) => {
                        tracing::warn!(
                            app = A::ID,
                            kind = match &answered {
                                Presented::Refused(why) => yantrik_ipc_transport::service_kind(why),
                                _ => "other",
                            },
                            "the running copy did not take the hand-over"
                        );
                        eprintln!("{said}");
                    }
                }
                *unanswered.borrow_mut() = None;
                Held::HandedOver
            }
        }
    });
    let Some(_instance) = claimed else {
        return match unanswered.into_inner() {
            Some(said) => startup_failed(A::ID, "launch", &said),
            None => ExitCode::SUCCESS,
        };
    };

    if let crate::settings::Health::Recovery(e) = &boot.settings_health {
        tracing::warn!(app = A::ID, "the settings could not be used; running on the defaults");
        problems::record_failure(A::ID, "settings", &e.to_string());
    }
    let model = match A::model(&boot) {
        Ok(model) => model,
        Err(declined) => return model_declined(A::ID, &declined, &problems::dir()),
    };
    let theme_now = theme::load();
    let ui = match first_window::<A>(&boot, &theme_now) {
        Ok(ui) => ui,
        Err(e) => return startup_failed(A::ID, "window", &e),
    };

    let wake: crate::queue::Wake = Arc::new(|| {
        let _ = slint::invoke_from_event_loop(drain_on_ui_thread);
    });
    let core = Core::<A>::new(
        model,
        ui,
        Parts {
            executor: Box::new(Threads::new(A::ID, JOB_THREADS, JOBS_WAITING)),
            timers: Box::new(|sink| Box::new(SlintTimers::new(sink))),
            lane: Box::new(|report| Box::new(Threaded::new(A::ID, report))),
            settings: store,
            paths: boot.paths.clone(),
            wake,
            for_mind: boot.for_mind,
        },
    );
    install(&core);
    // How many windows of the person's are open, for the shell's lists (`report`).
    core.report_windows_to(crate::report::Reporter::for_instance(&instance));
    core.set_theme(theme_now);
    // A file of an older schema is rewritten at this one, once.
    core.flush_settings();
    // The settings file (an outside edit), the shell's theme and the documents' files, watched
    // until the end.
    let _watch = Watch::start(
        A::ID,
        boot.paths.config_file().to_path_buf(),
        theme_now,
        core.watched(),
        core.notice(),
    );

    wire_first_window(&core);
    core.render_all();
    if service {
        // No window, and nothing for the person: their launch brings both (`cx/serve.rs`).
        core.start_service();
    } else {
        core.start();
        // The launch is applied once, here (§2.2 step 11): the files to open, or the deep link.
        core.event(Event::Launch(boot.launch.clone()));
    }

    // The surface: the app's intents, `present` for the desktop's own handover, and `launch`
    // for a second copy's. Served only now that commands can be applied, on the instance's own
    // socket (`app-<id>[-<profile>].sock`).
    //
    // A service start has made no window, so Slint has no platform yet: a call that arrived over
    // the socket before the loop's first turn would be answered `NoEventLoopProvider`, and a wake
    // would be dropped. It is served from the loop's first turn instead, and the wakes dropped
    // before it are drained once (the review of efafef94, F2). A person's start made its window,
    // so the platform exists, and serves at once.
    let serve_core = core.clone();
    let serve_instance = instance.clone();
    let serve: Rc<dyn Fn()> = {
        let once = RefCell::new(Some((table, serve_instance)));
        Rc::new(move || {
            let Some((table, instance)) = once.borrow_mut().take() else { return };
            let core = &serve_core;
            let registry = intents::registry(core, table);
            let registry = crate::control::App::from_registry(registry).serve_as(&instance);
            core.attach_registry(registry);

            // A second launch's `present` goes through the core, which knows which windows are open.
            let presenting = Rc::downgrade(core);
            crate::present::install(move || presenting.upgrade().ok_or("the app is closing")?.present());
            // `app.reveal`: the shell's hold of Y dims every open window of this app.
            let revealing = Rc::downgrade(core);
            crate::control::reveal::install(move |order| {
                revealing.upgrade().map_or(0, |core| core.apply_reveal(order.on, &order.ids))
            });
            crate::control::look::install(core.notice());
            // A logout or a shutdown (SIGTERM, SIGHUP) asks the app, so it can save, rather than
            // killing it (`quit`). Without the handler the signals keep their default.
            if let Err(_e) = crate::quit::listen::<A>(core.post(), crate::quit::SIGNAL_DEADLINE) {
                tracing::warn!(app = A::ID, "SIGTERM and SIGHUP will end the app unasked");
            }
            drain_on_ui_thread();
        })
    };
    if service {
        let first_turn = serve.clone();
        slint::Timer::single_shot(Duration::ZERO, move || first_turn());
    } else {
        serve();
    }
    // An exit asked for in `start` or for the launch ends here, with no loop: Slint drops a quit
    // posted before its loop runs. The first window is shown only if it is still open.
    let first_open = core.windows_open().contains(&WindowId::PRIMARY);
    let ending = match crate::event_loop::before_loop(core.exit_reason().is_some(), first_open) {
        crate::event_loop::BeforeLoop::Skip => {
            // No loop will run the first turn; the surface is served as it always was before the end.
            serve();
            crate::event_loop::Ending::Closed
        }
        crate::event_loop::BeforeLoop::Run { show_first } => {
            crate::event_loop::run_loop(core.primary().as_deref(), A::ID, show_first)
        }
    };
    // The compositor went (a logout, or a shutdown that signals the whole session at once): no
    // one is there, and the app is owed its logout before the end, as it is for a signal.
    if ending == crate::event_loop::Ending::DisplayGone {
        core.display_gone();
    }
    core.shutdown(GRACE);
    DRAIN.with(|cell| *cell.borrow_mut() = None);
    // The control surface's thread is still serving, so nothing removes the mind door it bound;
    // this is the exit every ending reaches.
    crate::control::clear_mind_door();
    // A close, an `fx.exit()` and a logout are all 0; only a loop that failed with the display
    // still there is 1, and that one has its problem record.
    match ending {
        crate::event_loop::Ending::Failure if core.exit_reason().is_none() => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}

/// The drain, and the first window's close handler and activation, on the UI thread.
fn install<A: App>(core: &Rc<Core<A>>) {
    let for_drain = core.clone();
    DRAIN.with(|cell| *cell.borrow_mut() = Some(Box::new(move || for_drain.drain())));
    // A service start has no window yet; the person's arrival makes and binds it.
    let Some(ui) = core.primary() else { return };
    core.hear_window(WindowId::PRIMARY, &ui);
    let post = core.post();
    use slint::ComponentHandle as _;
    ui.window().on_close_requested(move || {
        // The app decides (`App::event`): a close now, or a flow that ends in `fx.close`.
        let _ = post.post(Inbound::Event(Event::CloseRequested(WindowId::PRIMARY)));
        drain_on_ui_thread();
        slint::CloseRequestResponse::KeepWindowShown
    });
}

fn startup_failed(id: &str, what: &str, sentence: &str) -> ExitCode {
    failed_into(&problems::dir(), id, what, sentence)
}

/// Ends a start the app's model declined, filing into `records` when it is a failure. A copy the
/// app found another copy for (`Startup::handed_over`) did what a second launch is for, exactly
/// as the framework's own hand-over above: logged at info, exit 0, nothing filed.
fn model_declined(id: &str, declined: &Startup, records: &Path) -> ExitCode {
    if declined.is_handed_over() {
        tracing::info!(app = id, "the app was already running; the start was handed over");
        return ExitCode::SUCCESS;
    }
    failed_into(records, id, "model", &declined.sentence)
}

fn failed_into(records: &Path, id: &str, what: &str, sentence: &str) -> ExitCode {
    eprintln!("{id}: {sentence}");
    tracing::error!(app = id, kind = what, "the start failed");
    problems::record_failure_in(records, id, what, sentence);
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-runner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("problems")
    }

    /// The runner makes its first window only through [`first_window`], handing it the boot it was
    /// started with: the service fact is read there, from the boot, and the runner has no copy of
    /// it to get wrong (the review of efafef94, F1). `run` needs a display, so this is pinned as
    /// the text of the runner: one call, with that boot, and no window made any other way.
    #[test]
    fn the_runner_asks_the_one_function_for_its_first_window_with_its_own_boot() {
        let whole = include_str!("runner.rs");
        let run = whole.split("#[cfg(test)]").next().unwrap_or_default();
        let flat: String = run.split_whitespace().collect();
        assert_eq!(flat.matches("first_window::<A>(&boot,&theme_now)").count(), 1, "one call, with the runner's boot");
        assert_eq!(flat.matches("first_window::<A>(").count(), 1, "and no other");
        assert_eq!(flat.matches("Ui::make()").count(), 1, "the one place that makes a window (made_window)");
        assert!(flat.contains("made_window::<A>(theme)"), "and it is the shared one");
    }

    /// A window is named after it is made: before the first one there is no platform, and Slint
    /// refuses the app id without saying more than an error nobody saw (`boot::name_windows`).
    /// Naming needs a display, so the order is pinned as the text of `made_window`.
    #[test]
    fn a_window_is_given_its_app_id_after_it_is_made() {
        let whole = include_str!("runner.rs");
        let run = whole.split("#[cfg(test)]").next().unwrap_or_default();
        let made = run.find("A::Ui::make()").expect("made_window makes the window");
        let named = run.find("boot::name_windows(A::ID)").expect("made_window names it");
        assert!(made < named, "the app id is set after the window is made, never before");
        assert_eq!(run.matches("boot::name_windows(").count(), 1, "in the one place the runner makes a window");
        // `cx/windows.rs` makes later windows (`open_window`) without naming them, and does not
        // need to: Slint's app id is process-wide, and `open_window` refuses unless one of the
        // app's windows is already open, so the id was set when that one was made.
    }

    #[test]
    fn a_start_another_copy_took_exits_0_and_files_nothing() {
        let dir = records("handed-over");
        let declined = Startup::handed_over("Already running on this library.");
        assert_eq!(model_declined("runner-test", &declined, &dir), ExitCode::SUCCESS);
        assert!(problems::list_in(&dir).is_empty(), "a hand-over was filed as a problem");
    }

    #[test]
    fn a_model_that_cannot_start_exits_1_and_is_filed() {
        let dir = records("refused");
        let declined = Startup::new("The library is a newer format.");
        assert_eq!(model_declined("runner-test", &declined, &dir), ExitCode::from(1));
        let filed = problems::list_in(&dir);
        assert_eq!(filed.len(), 1, "a failed start left no record");
        assert_eq!(filed[0].1.program, "runner-test");
        assert_eq!(filed[0].1.message, "model: The library is a newer format.");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The mind door goes with the app that bound it, and no further (#984).
    ///
    /// The exit path needs a display, so the rule `run` applies on the way out is driven here: the
    /// door this process bound is gone, a door it was refused is not. Driven on a bookkeeping of the
    /// test's own rather than the app's, because this test binary runs a control surface of its own
    /// on a thread that records *its* door in the app's — see [`BoundDoor`].
    #[cfg(unix)]
    #[test]
    fn the_door_this_app_bound_goes_when_the_app_does() {
        use crate::control::BoundDoor;

        let dir =
            std::env::temp_dir().join(format!("yantrik-runner-door-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Two doors, bound the way `bind_door` binds them. Only one belongs to this process: the
        // other is a copy that holds the name, and its door is not this one's to delete.
        let ours = dir.join("app-ours.sock");
        let theirs = dir.join("app-theirs.sock");
        let _ours = std::os::unix::net::UnixListener::bind(&ours).unwrap();
        let _theirs = std::os::unix::net::UnixListener::bind(&theirs).unwrap();
        let bound = BoundDoor::new();

        // An app that never got a door has nothing to remove.
        bound.clear();
        assert!(ours.exists() && theirs.exists(), "an exit removed a door nobody bound");

        bound.note(ours.clone());
        bound.clear();
        assert!(!ours.exists(), "the door this app bound outlived it");
        assert!(theirs.exists(), "a door this app did not bind was removed");

        // A second exit: a file already gone is not an error, and nothing of another copy's goes.
        bound.clear();
        assert!(theirs.exists());

        let _ = std::fs::remove_dir_all(dir);
    }
}
