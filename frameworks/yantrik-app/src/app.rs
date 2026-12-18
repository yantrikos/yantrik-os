//! What an app is to the framework: one trait, and the runner drives it
//! (design/app-framework-2026-10-21.md, §2).
//!
//! There is no base struct to inherit from. The app implements [`App`]; the runner makes the
//! window, keeps the model on the UI thread, applies every command through [`App::update`],
//! draws the result through [`App::render`], and ends the process in order. Step 2 of the
//! design: the model, commands, effects, jobs and timers. The surface's intents (step 3), the
//! manifest, paths and settings (step 4) and the clients (step 5) are added beside these.

use std::ffi::OsString;

use crate::control::View;
use crate::cx::Cx;
use crate::drafts::Drafts;
use crate::effects::Effects;
use crate::intents::Intents;
use crate::launch::Launch;
use crate::paths::Paths;
use crate::refused::Refused;
use crate::settings::{Health, Settings, Store};
use crate::window::Window;

/// One window of the app. `PRIMARY` is the one the runner makes at start; the design allows
/// more, and nothing here assumes there is only one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u32);

impl WindowId {
    pub const PRIMARY: WindowId = WindowId(0);
}

/// Why the process was asked to end. As `Event::ExitRequested`, it says who asked, and so
/// whether anyone is there to answer a question (`crate::quit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// The last window closed, or a linger after it ran past its backstop (`fx.linger`).
    LastWindowClosed,
    /// The app ended itself (`fx.exit()`): the reason recorded, never raised as an event by the
    /// framework.
    App,
    /// The session or the system is ending the process: SIGTERM (a shutdown, a logout, a kill),
    /// SIGHUP (the session hung up), or the display went (the compositor exited). No one is there
    /// to answer, and the process is killed after a grace period whatever the app does: save
    /// without asking, then `fx.exit()`. A bounded chance to save, not a completed interactive
    /// save; after a signal the framework ends the process itself if the app has not within
    /// [`crate::quit::SIGNAL_DEADLINE`]. Hand the save over in the command that answers (a draft
    /// checkpointed, the settings saved): at the end, a `then` or a job's result still queued is
    /// not applied.
    Logout,
    /// A person asked the app to quit: the app's `fx.request_quit()`, from Ctrl+Q or a Quit
    /// menu. Someone is there to answer: the app may ask about unsaved work, once over every
    /// window, and the person may cancel, which keeps the app running.
    Person,
}

/// Something the framework saw that the app may turn into a command. `S` is the app's
/// [`App::Settings`].
#[derive(Debug, Clone, PartialEq)]
pub enum Event<S> {
    /// The first launch, once, after `start`; and every launch handed over by a second copy. The
    /// files to open or the deep link's intent are in it. `None` opens nothing.
    ///
    /// The intent was admitted before it got here (`intents::admit`): its name is one this app
    /// declares, its arguments pass the declared parameters' check, and one that came by
    /// hand-over is graded standard or below. The app runs it as the person's own command.
    Launch(Launch),
    /// The person asked a window to close. `None` from [`App::event`] closes it now; a command
    /// keeps it open until something runs `fx.close(window)`, so "Save changes?" is a flow. The
    /// command that closes the last window may also run `fx.linger`, to finish work still in
    /// flight with no window before it ends.
    CloseRequested(WindowId),
    /// The process is asked to end: by a person (`ExitReason::Person`) or by the session or the
    /// system (`ExitReason::Logout`). `None` ends it now; a command may save first and then
    /// `fx.exit()`, or, for a person's quit, ask and keep running when the person cancels.
    ExitRequested(ExitReason),
    /// A window became the active one: the window manager gave it the keyboard (winit's
    /// `Focused(true)`), because the person clicked into it, switched to it or brought it back,
    /// or because it was just shown. Raised once per activation: a window that is already active
    /// raises nothing more, so it fires again only after the window lost the activation to
    /// another window, this app's or another's. Never raised when a window loses the activation,
    /// for a window that is closed, or where there is no window manager (the headless platform;
    /// a test raises it with `TestApp::activate`). The window manager's hook only queues it; it
    /// is applied in the drain right after, and one queued behind a command that closed its
    /// window is dropped. `None` does nothing.
    Activated(WindowId),
    /// A second launch brought this window to the person: the desktop's `present`, or a launch
    /// handed over (`launch`, after its `Event::Launch`). Raised once the window is shown, every
    /// time, whether or not the window manager then gives it the keyboard, so it is the reliable
    /// word that the person is back; `Activated` follows only if the window manager says so.
    ///
    /// During a linger (`fx.linger`) no window is open, and the first window is opened again,
    /// drawn whole from the model: the linger is over, the app runs on as before it closed, and
    /// this is where it cancels the exit it was waiting to make. `None` does nothing.
    Presented(WindowId),
    /// The last `fx.save_settings` reached the disk. `None` does nothing.
    SettingsSaved,
    /// A save did not reach the disk; the value is kept in memory and will be tried again with
    /// the next save. `None` files a problem record and does nothing else; an app with a notice
    /// line shows the sentence.
    SettingsNotSaved(String),
    /// The settings file was edited outside this app and nothing of this app's was pending: the
    /// value is the file's now. `None` leaves the model as it was, so an app that keeps its
    /// settings in its model answers this with the command that adopts them.
    SettingsChangedOutside(S),
    /// The settings file was edited outside this app while a save of this app's was pending.
    /// `None` keeps this app's value and writes it, and files a problem record saying an outside
    /// edit lost (never silently, §6); an app that prefers the file answers with a command that
    /// saves `outside`. A file repaired by hand while the app was in recovery is not a conflict:
    /// the repair is the person's choice and arrives as `SettingsChangedOutside`.
    SettingsConflict { outside: S, mine: S },
    /// The last `fx.save_draft` of this name reached the disk. `None` does nothing.
    /// A discard raises nothing: this means the draft is on disk at its latest revision.
    DraftSaved(String),
    /// A draft did not reach the disk. `None` files a problem record.
    DraftNotSaved { name: String, why: String },
    /// Whether the Mind can answer changed (the shell came or went, a model answered or did not),
    /// as the housekeeping thread heard it. An app with an AI control shows `reach.hint()` in its
    /// place, or offers it again. `None` does nothing.
    ReachChanged(yantrik_mind::Reach),
    /// The person turned Private mode on or off, as the housekeeping thread saw it (it looks every
    /// two to ten seconds, off the UI thread). An app that holds anything Private mode takes back
    /// lets go of it now, with no file read on its own paths. `None` does nothing.
    PrivacyChanged(bool),
    /// A watched document's file changed from what was last seen: another program wrote it,
    /// or it was moved or deleted (`fx.watch`). Our own saves are seen too; the document's
    /// [`observe`](crate::documents::Document::observe) tells them apart. `None` does nothing.
    FileChanged {
        key: String,
        seen: crate::documents::Observed,
    },
    /// A window `fx.open_window` returned the id of could not be made; nothing will be drawn for
    /// it, and the app drops what it attached to the id. `None` does nothing more: the failure is
    /// already logged and filed as a problem record.
    WindowNotOpened { window: WindowId, why: String },
    /// The framework made the primary window at the person's first arrival at an instance an agent
    /// started (`crate::service`): it is wired, and about to be drawn whole from the model and shown.
    /// An app that keeps something per window makes it here. `None` does nothing.
    Opened(WindowId),
}

/// What the runner knows before any window exists.
#[derive(Debug, Clone)]
pub struct Boot<S = ()> {
    /// The command line after the program name, as given.
    pub args: Vec<OsString>,
    /// What the command line asked for: files, or a deep link. Read here; applied once as
    /// `Event::Launch` after `start`.
    pub launch: Launch,
    /// Where this app's files are.
    pub paths: Paths,
    /// The drafts found at start, by name. The app reads back what it kept.
    pub drafts: Drafts,
    /// The settings as read from disk (migrated if older), or the defaults when there is no file
    /// or it could not be used.
    pub settings: S,
    /// Whether the settings file is this app's to write. In recovery the app runs on the
    /// defaults, and a save is held in memory until the person chooses to replace the file
    /// (`fx.replace_settings_file`).
    pub settings_health: Health,
    /// The Mind, as this process reaches it: the live one under the runner, a fake under a
    /// test. An app with an agent rail hands it to its `Rail`.
    pub mind: std::sync::Arc<dyn yantrik_mind::Mind>,
    /// The platform's services, typed: live under the runner, fakes under a test unless the
    /// test gives its own. An app's jobs call them; nothing here does.
    pub services: crate::services::Services,
    /// This copy is drawn for a Mind (Mind View), where an agent reads the window as text. An app
    /// with content an agent must not read masks it when this is set; see [`crate::for_mind`].
    pub for_mind: bool,
    /// This copy was started for an agent (`--service`, see [`crate::service`]), with no window:
    /// it loads its store and serves intents and `describe`, and does nothing for the person until
    /// their first window opens. `start` and the launch wait for it.
    pub service: bool,
    /// What the files say about see-through windows: the app's own setting and the default for all
    /// apps (`see_through.rs`). The app's own setting in its settings file (`App::see_through_in_settings`)
    /// is looked at by [`crate::see_through::State::for_boot`].
    pub see_through: crate::see_through::Files,
}

impl<S: Settings> Boot<S> {
    /// Parses the launch, opens the settings and reads the drafts at `paths`, and makes the boot
    /// the app's `model` is given. An unusable settings file is `settings_health`, not an error;
    /// a command line the app does not take is.
    pub fn open(
        paths: Paths,
        args: Vec<OsString>,
        mind: std::sync::Arc<dyn yantrik_mind::Mind>,
        services: crate::services::Services,
    ) -> Result<(Boot<S>, Store<S>), Startup> {
        Self::open_as(paths, args, mind, services, crate::for_mind::from_env())
    }

    /// [`Boot::open`] with `for_mind` given rather than read from the environment: for a test.
    pub fn open_as(
        paths: Paths,
        args: Vec<OsString>,
        mind: std::sync::Arc<dyn yantrik_mind::Mind>,
        services: crate::services::Services,
        for_mind: bool,
    ) -> Result<(Boot<S>, Store<S>), Startup> {
        let (service, args) = crate::service::split_flag(args);
        // A service start is the shell's, on the person's display and without the Mind marker. One
        // drawn for a Mind is somebody else's, and never claims the instance (#978 H1).
        if service {
            if let Some(said) = crate::service::start_refusal(paths.id(), for_mind) {
                return Err(Startup::new(said));
            }
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"));
        let launch = Launch::parse(paths.id(), paths.profile(), &cwd, &args)?;
        if service && !launch.is_empty() {
            return Err(Startup::new("A service start takes nothing to open: it starts the app with no window."));
        }
        // Settings from the old shared place, once, before the app's own file is opened. The look
        // is the person's, taken at their own start: an agent's start (#1043) writes nothing, and
        // the old file stays where it is as the backup until then.
        if !service {
            crate::settings::former::import::<S>(&paths);
        }
        let store = Store::<S>::open(paths.config_file().to_path_buf(), paths.id());
        let drafts = Drafts::read(paths.state_dir());
        let paths_for_files = paths.clone();
        let boot = Boot {
            args,
            launch,
            drafts,
            paths,
            settings: store.get().clone(),
            settings_health: store.health().clone(),
            mind,
            services,
            for_mind,
            service,
            see_through: crate::see_through::Files::read(&paths_for_files),
        };
        Ok((boot, store))
    }
}

/// Why this copy of the app does not go on to run.
///
/// Most often it could not start: printed as a sentence, filed as a problem, exit 1. Or another
/// copy took this launch ([`Startup::handed_over`]): the start worked as meant, so it is logged
/// and exits 0 with nothing filed, as the framework's own hand-over to a running copy does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    pub sentence: String,
    handed_over: bool,
}

impl Startup {
    /// The app could not start, and `sentence` says why.
    pub fn new(sentence: impl Into<String>) -> Startup {
        Startup {
            sentence: sentence.into(),
            handed_over: false,
        }
    }

    /// Another copy of the app has taken this launch: an app's own claim beyond the framework's
    /// (one copy per library, say) found the copy that holds it. Not a failure.
    pub fn handed_over(sentence: impl Into<String>) -> Startup {
        Startup {
            sentence: sentence.into(),
            handed_over: true,
        }
    }

    pub fn is_handed_over(&self) -> bool {
        self.handed_over
    }
}

impl std::fmt::Display for Startup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sentence)
    }
}

/// Which parts of the model a command changed, so `render` redraws those. A part is a feature's
/// name (`forecast::PART`). All parts unless an `update` narrowed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    All,
    Parts(Vec<&'static str>),
}

impl Changed {
    pub fn all() -> Changed {
        Changed::All
    }

    pub fn none() -> Changed {
        Changed::Parts(Vec::new())
    }

    pub fn has(&self, part: &str) -> bool {
        match self {
            Changed::All => true,
            Changed::Parts(parts) => parts.contains(&part),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Changed::Parts(p) if p.is_empty())
    }

    pub(crate) fn add(&mut self, part: &'static str) {
        if let Changed::Parts(parts) = self {
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
    }
}

/// An app, as the runner drives it.
pub trait App: Sized + 'static {
    /// The primary window's generated component. `yantrik_app::window!(X)` makes it a `Window`.
    type Ui: Window;
    /// Plain Rust, composed of feature models. Never holds a Slint handle or a list model.
    type Model: 'static;
    /// Plain data, `Send` and `Clone`: it crosses from worker threads, timers (which make one
    /// each time they fire) and the surface's thread.
    type Command: Send + Clone + 'static;
    /// What the app remembers between runs: typed, with a schema number, kept at
    /// `Paths::config_file`. `()` for an app with nothing to remember.
    type Settings: Settings;

    /// The app's one id: the instance claim, the socket, the tracing target. The manifest
    /// (step 4) supplies it from `yantrik.toml`.
    const ID: &'static str;

    /// A window hosted by another controller can keep its public interface there.
    /// Files has a private connection to the shell, which already serves files_*.
    /// Publishing app-files.sock would give callers two different views of Files.
    const PUBLISH_SURFACE: bool = true;

    /// An app whose one place is a Mind's display, inside Mind View: the Mind desk, whose bars the
    /// nested compositor keeps around the apps (#1023). Every other app refuses to start there
    /// (`service::start_refusal`: the instance is on the person's display, #978), and this one
    /// refuses to start anywhere else, saying so, so a copy is never a window on the person's
    /// desktop pretending to be a wall of someone else's room. Default false: an app is the
    /// person's. Setting it is an exception to a rule that keeps the person's apps out of a Mind's
    /// room: it must pass a security review, and a test holds the list to one app.
    const ON_MINDS_DISPLAY: bool = false;

    /// An app that has windows of a Mind's own (the Terminal, #1742): a start drawn for a Mind is
    /// allowed for it only as a Mind-window instance, profile `i<N>`
    /// (`service::is_mind_window_profile`). The person's instance, any other profile and every
    /// other app stay refused. Default false; a test holds the list to the Terminal.
    const MIND_WINDOWS: bool = false;

    /// This launch needs a window the compositor can see through (#1578), given what the app
    /// kept. The software renderer hands the compositor a buffer with no alpha (softbuffer's
    /// Wayland buffers are `Xrgb8888`), so an app that answers true here starts on FemtoVG
    /// instead, and only this app: no other app's renderer changes. Default false.
    fn wants_alpha_window(_settings: &Self::Settings) -> bool {
        false
    }

    /// The lowest see-through setting this app offers (`see_through.rs`). An app that does not
    /// back its text with a ground-coloured backing cannot go below `UNBACKED_LOWEST`; one that
    /// does (the Terminal's rows) says `see_through::LOWEST`.
    const SEE_THROUGH_MIN: i64 = crate::see_through::UNBACKED_LOWEST;

    /// The app's window is the kit's `AppWindow` and so can be see-through. An app whose window is
    /// not (the Mind desk's, a plain `Window`) says false: it is never asked for a see-through
    /// renderer, shows no slider and keeps no setting.
    const SEE_THROUGH_WINDOW: bool = true;

    /// The name the person knows the app by, for "Takes effect the next time {name} opens".
    const SEE_THROUGH_NAME: &'static str = "this app";

    /// A see-through setting this app already kept in its own settings before the framework kept
    /// one (the Terminal's): used while the app's `see-through.json` does not exist yet. `None`,
    /// the default: nothing was kept there.
    fn see_through_in_settings(_settings: &Self::Settings) -> Option<i64> {
        None
    }

    /// The setting as the app's model holds it, for an app that keeps it in its model as well
    /// (the Terminal's `set_opacity`): read after every command, and when it differs from what
    /// the window shows, the window follows and the framework keeps it. `None`, the default: the
    /// framework is the only keeper.
    fn see_through_in_model(_model: &Self::Model) -> Option<i64> {
        None
    }

    /// The command an app takes when the person moves the window's slider, for an app that holds
    /// the setting in its model (`see_through_in_model`). `None`, the default: the framework sets
    /// it itself.
    fn see_through_command(_percent: i64) -> Option<Self::Command> {
        None
    }

    /// A Mind may be given a window of this app. No app is (design #978, step 1): an agent drives
    /// an app through its intents and `describe`, and the shell starts the app with no window
    /// when it is asked. The shell's list of the framework's apps carries the same declaration
    /// (`yantrik-shell-core`'s `framework`), held to this by a test.
    const VIEWABLE: bool = false;

    /// Build the model before any window exists. No UI. `boot.settings` is what was saved.
    /// `Err(Startup::new(..))` when the app cannot start; `Err(Startup::handed_over(..))` when
    /// another copy has taken this launch, which ends the process quietly.
    fn model(boot: &Boot<Self::Settings>) -> Result<Self::Model, Startup>;

    /// Bind the window's callbacks to commands. Once, on the UI thread, after the window is made
    /// and themed.
    fn wire(cx: &Cx<Self>);

    /// Bind a window opened later (`fx.open_window`) to commands, as `wire` does the first.
    /// The id is the window's, so a command can say which window it came from. The default
    /// binds nothing.
    fn wire_window(cx: &Cx<Self>, ui: &Self::Ui, window: WindowId) {
        let _ = (cx, ui, window);
    }

    /// What the instance does however it started, for the person or for an agent: the effects
    /// that load the store and keep it current, so intents and `describe` answer. Nothing the
    /// person sees may be here: no dialog, notification, account connection, migration that
    /// asks, recovery prompt or indexing beyond what an intent needs. The default does nothing,
    /// so an app that has not declared what its start does serves from its model alone.
    fn start_service(model: &Self::Model, fx: &mut Effects<Self>) {
        let _ = (model, fx);
    }

    /// What the instance does once the person has a window: after `start_service`, at once when
    /// the person started it, or when their first window opens when an agent did. Recovery
    /// belongs here, with anything else the person sees.
    ///
    /// The first effects: an initial fetch, timers. After `wire` and the first `render`.
    fn start(model: &Self::Model, fx: &mut Effects<Self>) {
        let _ = (model, fx);
    }

    /// The only function that changes the model. Validate before changing anything: a
    /// `Refused` must leave the model as it was, and no effect it requested is run.
    fn update(
        model: &mut Self::Model,
        command: Self::Command,
        fx: &mut Effects<Self>,
    ) -> Result<(), Refused>;

    /// The only function that writes Slint properties. After every applied command, with the
    /// parts that changed; once at start with `Changed::All`.
    fn render(ui: &Self::Ui, window: WindowId, model: &Self::Model, changed: &Changed);

    /// Whether work is in flight that the person or a Mind started and would lose if the app
    /// ended: a transfer, a command running in a shell, a render. A windowless on-demand app is
    /// not ended by the idle wait (`service::IDLE`) while this is true; the wait starts over.
    /// Read the model's own facts; never recompute them. Default false.
    fn busy(model: &Self::Model) -> bool {
        let _ = model;
        false
    }

    /// The Mind's view of the app: a projection of the committed model, never the model itself
    /// (no caches, no credentials). Runs on every `describe` and around every `act`.
    fn describe(model: &Self::Model) -> View {
        let _ = model;
        View::new(Self::ID)
    }

    /// The commands the Mind, keys and menus may raise by name (`intents::Intent`).
    fn intents(table: &mut Intents<Self>) {
        let _ = table;
    }

    /// A framework event the app may turn into a command. `None` takes the default.
    fn event(event: Event<Self::Settings>, model: &Self::Model) -> Option<Self::Command> {
        let _ = (event, model);
        None
    }

    /// The agent rail's commands as this app's own (`Some(Command::Rail(command))` for an app
    /// with a rail, see `rail`). `None` means the app has no rail: the framework arms no refresh
    /// for it and routes nothing to it.
    fn rail(command: crate::rail::RailCommand) -> Option<Self::Command> {
        let _ = command;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_parts_accumulate_and_all_covers_everything() {
        let mut c = Changed::none();
        assert!(c.is_empty());
        c.add("forecast");
        c.add("forecast");
        assert_eq!(c, Changed::Parts(vec!["forecast"]));
        assert!(c.has("forecast") && !c.has("places"));
        let mut all = Changed::all();
        all.add("x");
        assert!(all.has("anything"));
    }
}
