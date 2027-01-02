//! See-through windows (#1578, #1660): how much of a window's ground lets the wallpaper and the
//! windows behind show through, for every app of the framework.
//!
//! The setting is a whole percent: 100 is opaque, exactly as a window always was. What a window
//! draws is [`ground_alpha`]. Where it is kept, and what beats what:
//!
//! 1. the app's own setting, set by hand from the window's menu (or by a Mind), kept in
//!    `<app config dir>/see-through.json` (`{"percent": 70}`), or for an app that already kept one
//!    in its own settings (the Terminal, `App::see_through_in_settings`) there;
//! 2. else the default for all apps, `<yantrik config dir>/see-through-default.json`
//!    (`{"percent": 85}`), which Settings > Appearance writes;
//! 3. else [`FIRST`].
//!
//! (2) and (3) are for a session whose graphics card draws. Where the processor draws, a window
//! that shows the wallpaper through needs software OpenGL, several times dearer than the software
//! renderer, so there a window is solid unless the person set that one by hand.
//!
//! Whatever is set, a window is never less solid than its colours need to be read
//! (`Look::least_solid`).
//!
//! "Reset all windows" is the absence of (1): the shell deletes the per-app files.
//!
//! # Readability
//!
//! Text is never drawn straight on the wallpaper. [`TEXT_ALPHA`] is the strength the ground must
//! reach *behind text*: an app that draws a backing of the ground colour under its text runs
//! (`App::SEE_THROUGH_BACKS_TEXT`, the Terminal's rows) can go down to [`LOWEST`]; an app that does
//! not can only go as low as [`UNBACKED_LOWEST`], where the plain ground alone holds the contrast.
//! Both are measured in this file's tests against a white wallpaper.

use std::path::{Path, PathBuf};

/// Opaque: the window as it always was.
pub const FULL: i64 = 100;

/// Where every window starts, and the least Settings offers for all of them.
pub const FIRST: i64 = 95;
pub const DEFAULT_LOWEST: i64 = UNBACKED_LOWEST;

/// The lowest setting an app that backs its text can offer. With [`TEXT_ALPHA`] under every run of
/// text, the window's ground itself may be this thin (30%) and the text still reads.
pub const LOWEST: i64 = 30;

/// The lowest setting for an app that does not back its text: its ground is all that lies under
/// the text, so it may not be thinner than [`TEXT_ALPHA`] allows.
pub const UNBACKED_LOWEST: i64 = 80;

/// The strength the ground colour must reach under text, so the dimmest text the kit draws
/// (`text-secondary`) holds 4.5:1 against a white wallpaper. Measured in `tests`.
pub const TEXT_ALPHA: f32 = 0.80;

/// The kit's dark ground (`bg-deep`) and dimmest text (`text-secondary`), the pair the contrast
/// is measured with.
pub const KIT_GROUND: (u8, u8, u8) = (0x0b, 0x12, 0x1c);
pub const KIT_DIMMEST_TEXT: (u8, u8, u8) = (0xb0, 0xbd, 0xce);

/// The per-app file's name, beside the app's settings.
pub const FILE: &str = "see-through.json";
/// The default's file name, in the shared config directory.
pub const DEFAULT_FILE: &str = "see-through-default.json";

/// The ground's strength for a setting: the percent itself, held to the app's range.
pub fn ground_alpha(percent: i64, min: i64) -> f32 {
    percent.clamp(min, FULL) as f32 / 100.0
}

/// The strength of a backing drawn *over* a ground of strength `ground`, so that the two together
/// reach [`TEXT_ALPHA`] (`1 - (1-ground)(1-backing) = TEXT_ALPHA`). 0 when the ground alone does.
pub fn backing_alpha(ground: f32) -> f32 {
    if ground >= TEXT_ALPHA {
        return 0.0;
    }
    (1.0 - (1.0 - TEXT_ALPHA) / (1.0 - ground)).clamp(0.0, 1.0)
}

/// The same as an 8-bit alpha, for a colour.
pub fn backing_alpha_u8(ground: f32) -> u8 {
    (backing_alpha(ground) * 255.0).ceil() as u8
}

/// The setting that applies: the app's own, else the default for all, else opaque; held to the
/// app's range.
pub fn resolve(kept: Option<i64>, default: Option<i64>, min: i64) -> i64 {
    kept.or(default).unwrap_or(FULL).clamp(min, FULL)
}

/// Whether a setting needs a window the compositor can see through: below 100, yes.
pub fn wants_alpha(percent: i64) -> bool {
    percent < FULL
}

/// Whether the renderer this process runs on gives the compositor alpha. The software renderer
/// does not (its Wayland buffers have no alpha channel).
pub fn backend_has_alpha(backend: &str) -> bool {
    backend != "winit-software"
}

/// Whether the session draws on the processor: software OpenGL asked for, or the software
/// renderer chosen. A see-through window is drawn through OpenGL, so there it costs more.
/// Read before the alpha renderer is chosen, which replaces `winit-software`.
pub fn processor_draws(libgl_always_software: &str, backend: &str) -> bool {
    libgl_always_software == "1" || backend == "winit-software"
}

thread_local! {
    /// Whether the session drew on the processor, noted by the runner before the renderer is chosen.
    /// None where no runner noted it (a test): there nothing is assumed of the session.
    static SESSION_PROCESSOR: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether windows can show the wallpaper through on this session without the processor paying for
/// it. What Settings asks before it offers the slider; the shell's own environment answers.
pub fn shows_through() -> bool {
    let libgl = std::env::var("LIBGL_ALWAYS_SOFTWARE").unwrap_or_default();
    let backend = std::env::var("SLINT_BACKEND").unwrap_or_default();
    !processor_draws(&libgl, &backend)
}

/// The runner notes it once, before `boot::choose_alpha_backend` replaces the renderer.
pub fn note_session() {
    let libgl = std::env::var("LIBGL_ALWAYS_SOFTWARE").unwrap_or_default();
    let backend = std::env::var("SLINT_BACKEND").unwrap_or_default();
    SESSION_PROCESSOR.with(|c| c.set(Some(processor_draws(&libgl, &backend))));
}

/// What holds for a window nobody set by hand, given the percent Settings kept for all of them.
pub fn default_for(kept: Option<i64>) -> Option<i64> {
    default_on(SESSION_PROCESSOR.with(std::cell::Cell::get), kept)
}

fn default_on(processor: Option<bool>, kept: Option<i64>) -> Option<i64> {
    match processor {
        None => kept,
        Some(true) => None,
        Some(false) => Some(kept.unwrap_or(FIRST).max(DEFAULT_LOWEST)),
    }
}

/// The one line under the slider when the processor draws (#1604: none when a GPU does).
pub const COST: &str = "Uses more processor on this computer.";

/// What the person reads beside the slider, and a screen reader says: how see-through the window
/// is. "Solid" when it is not (the kept level 100), else the share that shows through: 100 minus
/// the level (a kept 69 reads "31%", the Terminal's 30 reads "70%"). The kept level itself is
/// unchanged; only the words and the slider's direction are turned round.
pub fn readout(percent: i64, min: i64) -> String {
    let p = percent.clamp(min, FULL);
    if p >= FULL { "Solid".to_string() } else { format!("{}%", FULL - p) }
}

/// The slider's place for a kept level: 0 at solid, rising to the app's limit as the window gets
/// more see-through, so the slider moves the way its words say (right is more see-through).
pub fn step_of(percent: i64, min: i64) -> i32 {
    (FULL - percent.clamp(min, FULL)) as i32
}

/// The kept level for the slider's place: dragging right lowers it.
pub fn percent_of(step: i32, min: i64) -> i64 {
    FULL - i64::from(step).clamp(0, FULL - min)
}

/// The note under the slider while the window cannot show the setting yet: a setting below 100
/// kept, and this window started on the software renderer. Never a slider that silently does
/// nothing. `app` is the name the person knows the app by.
pub fn note(percent: i64, alpha_now: bool, app: &str) -> String {
    if wants_alpha(percent) && !alpha_now { format!("Takes effect the next time {app} opens") } else { String::new() }
}

// ── What is kept ────────────────────────────────────────────────────────────────────────────

/// The most a see-through file is read to: `{"percent": 100}` is a dozen bytes.
pub const MAX_FILE: u64 = 4096;

/// The percent in a file, or none for a file that is missing, a link (never followed), not a plain
/// file, larger than [`MAX_FILE`], unreadable, or not `{"percent": n}` with n a whole number from 1
/// to 100. A file is never trusted past its shape.
pub fn read_file(path: &Path) -> Option<i64> {
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_FILE {
        return None;
    }
    parse(&text)
}

pub fn parse(text: &str) -> Option<i64> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let p = value.get("percent")?.as_i64()?;
    (1..=FULL).contains(&p).then_some(p)
}

fn writes() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, u32>> {
    static W: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, u32>>> = std::sync::OnceLock::new();
    W.get_or_init(Default::default)
}

fn count_write(path: &Path) {
    *writes().lock().unwrap_or_else(|p| p.into_inner()).entry(path.to_path_buf()).or_insert(0) += 1;
}

/// How many times this process has written `path`: what the tests count a drag's writes with.
pub fn writes_to(path: &Path) -> u32 {
    writes().lock().unwrap_or_else(|p| p.into_inner()).get(path).copied().unwrap_or(0)
}

/// Keep a percent: mode 0600, written to a temporary name of its own (`create_new`, so nothing
/// already there, a link included, is written through) in the same folder, then renamed over the
/// file. A crash leaves the old one.
pub fn write_file(path: &Path, percent: i64) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("see-through"),
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let tmp = dir.join(unique);
    count_write(path);
    let result = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&tmp)?;
        out.write_all(serde_json::json!({ "percent": percent }).to_string().as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Where an app keeps its own setting.
pub fn app_file(config_file: &Path) -> PathBuf {
    config_file.with_file_name(FILE)
}

/// Where the default for all apps is kept: beside the shell's settings file.
pub fn default_file() -> PathBuf {
    crate::theme::settings_path().with_file_name(DEFAULT_FILE)
}

// ── What a window shows ─────────────────────────────────────────────────────────────────────

/// What the kit's window draws and its menu says, given to every window of the app.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// The ground's strength: 1.0 draws the window as it always was.
    pub alpha: f32,
    /// The slider's place, its top, and what it reads.
    pub step: i32,
    pub max_step: i32,
    pub readout: String,
    /// Under the slider: when the window cannot show it yet, and what it costs. Lines, joined.
    pub note: String,
}

impl View {
    /// A window that offers no slider (the app is not wired for it, or a test).
    pub fn none() -> View {
        View { alpha: 1.0, step: 0, max_step: 0, readout: String::new(), note: String::new() }
    }
}

/// The two files, read at start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub app: Option<i64>,
    pub default: Option<i64>,
}

impl Files {
    pub fn read(paths: &crate::paths::Paths) -> Files {
        Files { app: read_file(&app_file(paths.config_file())), default: read_file(&default_file()) }
    }
}

/// An app's see-through setting as the framework holds it.
#[derive(Debug, Clone)]
pub struct State {
    /// The app's name, for the note.
    pub name: String,
    pub min: i64,
    /// Set by hand, for this app.
    pub kept: Option<i64>,
    /// The default for all apps.
    pub default: Option<i64>,
    /// The least solid the look's colours allow (`Look::least_solid`); the runner keeps it.
    pub floor: i64,
    /// This process's renderer gives the compositor alpha.
    pub alpha_now: bool,
    /// The session draws on the processor.
    pub processor: bool,
    /// This window is a Mind's (Mind View): never see-through, and never touches the person's setting.
    pub for_mind: bool,
    /// Where the slider is being dragged to, before the hand lets go: drawn, not kept.
    pub preview: Option<i64>,
    /// Where the app's own file is. `None`: nothing is written (a test, or an app that keeps it in
    /// its own settings).
    pub file: Option<PathBuf>,
}

impl State {
    /// What an app starts with: its own file, else what it kept in its settings before, else the
    /// default for all. Whether the renderer has alpha and whether the processor draws are the
    /// session's, noted by the runner (`note_session`) and read here.
    pub fn start<A: crate::app::App>(paths: &crate::paths::Paths, settings: &A::Settings, files: Files, for_mind: bool) -> State {
        State {
            name: A::SEE_THROUGH_NAME.to_string(),
            min: A::SEE_THROUGH_MIN,
            kept: files.app.or_else(|| A::see_through_in_settings(settings)),
            default: default_for(files.default),
            floor: 0,
            alpha_now: backend_has_alpha(&std::env::var("SLINT_BACKEND").unwrap_or_default()),
            processor: SESSION_PROCESSOR.with(std::cell::Cell::get).unwrap_or(false),
            for_mind: for_mind || !A::SEE_THROUGH_WINDOW,
            preview: None,
            file: Some(app_file(paths.config_file())),
        }
    }

    /// [`State::start`] from a boot, for an app that wants the number before it has a window.
    pub fn for_boot<A: crate::app::App>(boot: &crate::app::Boot<A::Settings>) -> State {
        State::start::<A>(&boot.paths, &boot.settings, boot.see_through.clone(), boot.for_mind)
    }

    /// The setting that applies now.
    pub fn percent(&self) -> i64 {
        if self.for_mind {
            return FULL;
        }
        resolve(self.kept, self.default, self.min)
    }

    /// The window as it is drawn: the preview while the slider is held.
    pub fn shown(&self) -> i64 {
        match self.preview {
            Some(p) if !self.for_mind => p.clamp(self.min, FULL),
            _ => self.percent(),
        }
    }

    pub fn view(&self) -> View {
        if self.for_mind {
            return View::none();
        }
        let p = self.shown();
        let mut note = note(p, self.alpha_now, &self.name);
        if self.processor {
            if !note.is_empty() {
                note.push('\n');
            }
            note.push_str(COST);
        }
        View {
            // An app that backs its text may go as low as it likes.
            alpha: ground_alpha(if self.min < UNBACKED_LOWEST { p } else { p.max(self.floor) }, self.min),
            step: step_of(p, self.min),
            max_step: (FULL - self.min) as i32,
            readout: readout(p, self.min),
            note,
        }
    }

    /// The person (or a Mind) set it for this app. Kept; returns whether anything changed.
    pub fn set(&mut self, percent: i64) -> bool {
        if self.for_mind {
            return false;
        }
        self.preview = None;
        let p = percent.clamp(self.min, FULL);
        if self.kept == Some(p) {
            return false;
        }
        self.kept = Some(p);
        if let Some(file) = &self.file {
            if let Err(_e) = write_file(file, p) {
                tracing::warn!("the see-through setting could not be kept");
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
