//! Settings wiring — persistent user preferences via ~/.config/yantrik/settings.yaml.
//! AI provider management via ~/.config/yantrik/providers.yaml.

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

use crate::app_context::AppContext;
use crate::wire::provider_models::{list_models, ListedModel};
use crate::{
    AIModelData, AIProviderData, AIStatusData, AccentPreset, App, SettingsCategoryItem, ThemeMode,
};

// The accents Settings offers, and what a retired one falls back to, are one table shared with
// every app (yantrik_app_runtime::theme::ACCENTS), so the shell and an app can never disagree
// about which colour a saved name is.
use yantrik_app_runtime::theme::{offered_accent, ACCENTS};
pub use yantrik_app_runtime::theme::accent_name_to_index;

/// The wallpapers this OS ships, the default first.
///
/// Lake leads: it is what a new install and a reset get, and the picker shows it first. The
/// others stay selectable, and a person's saved choice is never replaced by the default — only a
/// settings file with no wallpaper in it (a new install) gets Lake.
///
/// The scenes are rendered by scripts/render-scene-wallpapers.py and the gradients by
/// scripts/render-wallpapers.py; both write into crates/yantrik-ui-slint/ui/wallpapers and both
/// are committed beside their output, so the desktop stays editable and reproducible rather
/// than being four PNGs somebody exported once.
/// What a new install and a reset start on.
pub const DEFAULT_WALLPAPER: &str = "lake";

pub const WALLPAPER_PRESETS: &[&str] = &[
    "lake",
    "serenity",
    "first-light",
    "nightfall",
    "aurora",
    "sunset",
    "ocean",
    "nebula",
];

/// All user-facing settings that persist across reboots.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub dark_mode: bool,
    pub accent_color: String,
    /// #rrggbb, or empty for the selected look's own colours.
    pub window_color: String,
    pub accent_override: String,
    pub tool_permission: String,
    pub auto_lock_secs: i32,
    pub dnd_mode: bool,
    /// Plain commands typed in the Lens are done with no AI (#1931). On unless the person turns it off.
    pub plain_commands: bool,
    /// The answer to a request made by voice is read aloud (#2111, "Answer aloud when I ask aloud"). On unless the person turns it
    /// off; a settings file that cannot be read counts as off (`load_file`).
    pub answer_aloud: bool,
    /// Resident (experimental, #1946): the day as a river of light. Off until the person turns it on; the one thing of it
    /// that is written to disk.
    pub resident_on: bool,
    pub wallpaper: String,
    /// The theme (a place: palette, accent, wallpaper) last chosen, by id. A file written before
    /// themes existed has none, and gets the default one.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Whether the person (or a mind they allowed) has chosen a theme. Until then the machine's
    /// files are left as they are at start: an upgrade must not rewrite a terminal's colours the
    /// person set themselves because a theme they never picked exists now.
    #[serde(default)]
    pub theme_chosen: bool,
    #[serde(default)]
    pub user_name: String,
    #[serde(default)]
    pub companion_name: String,
    /// Show the operator console (working-set rail, machine rail, ask bar) instead
    /// of a desktop. Off by default: the machine is for a person until told
    /// otherwise, and a console is unusable to someone who did not build it.
    #[serde(default)]
    pub agent_mode: bool,
    /// Where this machine is. Empty until something has worked it out or somebody has said.
    #[serde(default)]
    pub place: Place,
    /// The apps pinned to START, in the order they are shown.
    ///
    /// The shell's ids for its own apps (`notes`, `files`) and the catalogue's ids for everything
    /// else (`chromium`). An empty list is a choice and is kept as one — only a settings file
    /// that has never heard of pins gets the defaults.
    pub pinned_apps: Vec<String>,
    /// Which mind the person last chose to answer for them.
    ///
    /// Empty means the person never chose, and `default_mind::which()` is preferred once it is proven; the
    /// built-in companion answers until then. Kept here rather than in the harness host because
    /// the host's list is LIVE — a harness exists only while it is attached — and this is the
    /// opposite kind of fact: a preference that outlives every process involved, including the
    /// mind it names.
    #[serde(default)]
    pub preferred_mind: String,
    /// What a mind on the socket may do without being asked: `plan`, `ask` or `auto`.
    ///
    /// Deliberately never a bypass. `bypass` and `bypass_all` are never written here — a
    /// machine that booted into "do not ask me about anything" would be in a mode nobody had
    /// chosen in that sitting, and the only thing that makes bypass acceptable is that somebody
    /// picked it, just now, off a confirmation that said what it meant. A bypass persists the
    /// mode it will fall back to; see `mind_mode::persist`.
    #[serde(default)]
    pub mind_mode: String,
    /// Where an app a mind opens goes: into Mind View, a desktop of the mind's own inside one
    /// window (#239), or onto the person's desktop over whatever they were doing.
    ///
    /// On by default, as the issue asked: a mind acting on its own should not be putting windows
    /// over the person's work. It is a UI-only choice, like the mode — nothing on the socket sets
    /// it — because "put your windows on my desktop" is the person's to say.
    pub minds_open_in_mind_view: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            dark_mode: true,
            accent_color: "cyan".into(),
            window_color: String::new(),
            accent_override: String::new(),
            tool_permission: "sensitive".into(),
            auto_lock_secs: 300,
            dnd_mode: false,
            plain_commands: true,
            answer_aloud: true,
            resident_on: false,
            // Named rather than empty: an empty wallpaper draws the flat fallback gradient,
            // which is the one backdrop that makes the translucent surfaces above it pointless.
            wallpaper: DEFAULT_WALLPAPER.to_string(),
            theme: crate::wire::theme::DEFAULT.to_string(),
            theme_chosen: false,
            user_name: String::new(),
            companion_name: String::new(),
            agent_mode: false,
            place: Place::default(),
            pinned_apps: super::pins::DEFAULT_PINS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            preferred_mind: String::new(),
            // The behaviour that shipped before modes existed, so an upgrade changes nothing
            // about a machine somebody already trusts.
            mind_mode: "ask".into(),
            minds_open_in_mind_view: true,
        }
    }
}

/// Where the machine is.
///
/// Written here rather than held in memory so a person can read it, correct it, and have the
/// correction stick — which is the difference between a machine that detected something and a
/// machine that decided something on your behalf.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub city: String,
    pub region: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    /// IANA name, e.g. `America/Chicago`.
    pub timezone: String,
    /// `detected` or `chosen`. A detected place may be re-detected; a chosen one never is.
    pub source: String,
}

fn default_theme() -> String {
    crate::wire::theme::DEFAULT.to_string()
}

/// The live settings, so other wiring can persist one preference without keeping a second copy
/// of the file. Set by [`wire`]; everything below tolerates it being unset.
static LIVE: std::sync::OnceLock<SharedSettings> = std::sync::OnceLock::new();

/// Where this machine is, as far as it knows.
pub fn place() -> Place {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.place.clone(),
        None => load().place,
    }
}

/// Record where this machine is.
pub fn set_place(place: Place) {
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            settings.place = place;
        }
        persist(shared);
        return;
    }
    let mut settings = load();
    settings.place = place;
    save(&settings);
}

pub fn look_colours() -> (String, String) {
    if let Some(st) = LIVE.get().and_then(|s| s.lock().ok()) {
        return (st.window_color.clone(), st.accent_override.clone());
    }
    let st = load();
    (st.window_color, st.accent_override)
}

/// The id of the theme last chosen.
pub fn theme_id() -> String {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.theme.clone(),
        None => load().theme,
    }
}

/// Whether a theme has ever been chosen (see `UserSettings::theme_chosen`).
pub fn theme_chosen() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.theme_chosen,
        None => load().theme_chosen,
    }
}

/// Record a chosen theme: its id, and the dark flag, accent and wallpaper it brings, which are
/// the settings the rest of the shell reads. Saved at once, so the choice outlives a restart.
pub fn record_theme(theme: &crate::wire::theme::Theme) -> Result<(), String> {
    let apply = |settings: &mut UserSettings| {
        settings.theme = theme.id.clone();
        settings.window_color.clear();
        settings.accent_override.clear();
        settings.theme_chosen = true;
        settings.dark_mode = theme.dark;
        settings.accent_color = theme.accent.clone();
        settings.wallpaper = theme.wallpaper.clone();
    };
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            apply(&mut settings);
        }
        return persist(shared);
    }
    let mut settings = load();
    apply(&mut settings);
    save(&settings)
}

/// The apps pinned to START, in order.
pub fn pinned_apps() -> Vec<String> {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.pinned_apps.clone(),
        None => load().pinned_apps,
    }
}

/// Replace the pinned list.
pub fn set_pinned_apps(pins: Vec<String>) {
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            settings.pinned_apps = pins;
        }
        persist(shared);
        return;
    }
    let mut settings = load();
    settings.pinned_apps = pins;
    save(&settings);
}

/// Whether notifications are being held.
pub fn dnd_mode() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.dnd_mode,
        None => load().dnd_mode,
    }
}

/// Whether the dark style is on.
pub fn dark_mode() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.dark_mode,
        None => load().dark_mode,
    }
}

/// Whether plain commands typed in the Lens are done with no AI (Settings: "Plain commands without AI").
pub fn plain_commands() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.plain_commands,
        None => load().plain_commands,
    }
}

/// Whether the answer to a request made by voice is read aloud (Settings: "Answer aloud when I ask aloud"). If the settings cannot be
/// read, it counts as off.
pub fn answer_aloud() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.answer_aloud,
        None => load().answer_aloud,
    }
}

/// Switch it, and say whether the file was written: where it was not, the setting is what it was.
pub fn set_answer_aloud(on: bool) -> Result<(), String> {
    if let Some(shared) = LIVE.get() {
        let before = {
            let mut settings = shared.lock().map_err(|_| "Preference store unavailable".to_string())?;
            std::mem::replace(&mut settings.answer_aloud, on)
        };
        let saved = persist(shared);
        if saved.is_err() {
            if let Ok(mut settings) = shared.lock() {
                settings.answer_aloud = before;
            }
        }
        return saved;
    }
    let mut settings = load();
    settings.answer_aloud = on;
    save(&settings)
}

/// Whether Resident (experimental) is on (Settings: "Resident (experimental)"). Off unless the person turned it on.
pub fn resident_on() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.resident_on,
        None => load().resident_on,
    }
}

/// Hold or release notifications, and say whether the file was written.
///
/// The one writer for this preference, and the only setting whose writer hands the failure
/// back. The settings screen used to be the whole of it: its toggle flipped the property on
/// screen, called `persist` and dropped the `Result`. That is fine for a row with a "Not saved"
/// line under it and wrong for `set_do_not_disturb`, whose caller gets `settled` and nothing
/// else to read — a mind that turns notifications off for the night needs to hear about a
/// read-only settings file now, not discover it at the next restart.
///
/// Written even when the shell is already in the asked-for state. A copy in memory that says
/// `true` over a file that says `false` is what a dropped write leaves behind, and asking for
/// `true` a second time is how somebody repairs it.
pub fn set_dnd_mode(on: bool) -> Result<(), String> {
    if let Some(shared) = LIVE.get() {
        // A lock we cannot take is a write we cannot make: `persist` locks the same mutex and
        // returns that as the error, rather than this reporting success over an unchanged value.
        if let Ok(mut settings) = shared.lock() {
            settings.dnd_mode = on;
        }
        return persist(shared);
    }
    let mut settings = load();
    settings.dnd_mode = on;
    save(&settings)
}

/// Which mind the person last chose. Empty if they never have.
pub fn chosen_mind() -> String {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.preferred_mind.clone(),
        None => load().preferred_mind,
    }
}

/// Which mind should answer: the one the person chose, or the default (`default_mind::which`) when they never have.
pub fn preferred_mind() -> String {
    preference(&chosen_mind(), crate::default_mind::which()).to_string()
}

/// The rule [`preferred_mind`] applies, apart from where the choice is kept and which mind is the
/// default (`default_mind::default_for`). Any choice wins, the built-in included: the default fills
/// only the absence of one.
pub fn preference<'a>(chosen: &'a str, default: &'a str) -> &'a str {
    if chosen.is_empty() {
        default
    } else {
        chosen
    }
}

/// Remember which mind they chose.
///
/// Through the shared handle when there is one: a direct load-modify-save would be silently
/// undone by the next `persist`, which writes the whole struct from memory and would know
/// nothing about this field having changed on disk.
pub fn set_preferred_mind(id: &str) {
    let previous = chosen_mind();
    // The default as it was before this choice: a Mind that ran as the default is stopped by choosing
    // another, though `previous` is empty then.
    let default = crate::default_mind::which();
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            if settings.preferred_mind == id {
                return;
            }
            settings.preferred_mind = id.to_string();
        }
        persist(shared);
    } else {
        let mut settings = load();
        if settings.preferred_mind == id {
            return;
        }
        settings.preferred_mind = id.to_string();
        save(&settings);
    }
    // The image carries Yantrik Mind but never starts it (#1759): choosing it starts its service,
    // and choosing another mind stops it.
    if let Some(verb) = crate::harness_install::mind_unit_change(&previous, default, id) {
        crate::harness_install::apply_mind_unit_change(verb);
    }
}

/// What a mind on the socket may do without being asked. Empty means the file predates modes.
///
/// Read through the same shared handle as `place()` and `preferred_mind()`, for the same reason:
/// a direct load here and a `persist` there would each write the whole struct from their own copy
/// and quietly undo each other.
pub fn mind_mode() -> String {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.mind_mode.clone(),
        None => load().mind_mode,
    }
}

/// Record the mode. Never called with a bypass — see the field's comment and `mind_mode::persist`.
pub fn set_mind_mode(mode: &str) {
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            if settings.mind_mode == mode {
                return;
            }
            settings.mind_mode = mode.to_string();
        }
        persist(shared);
        return;
    }
    let mut settings = load();
    if settings.mind_mode == mode {
        return;
    }
    settings.mind_mode = mode.to_string();
    save(&settings);
}

/// Where the mail sense keeps its own state: a file of its own, beside the settings, with one writer
/// (`control_mail_sense::state`). The general settings never write it.
pub fn mail_sense_state_path() -> std::path::PathBuf {
    std::path::Path::new(&settings_path()).with_file_name("mail_sense_state.json")
}

/// Whether apps a mind opens go into Mind View rather than onto the person's desktop.
pub fn minds_open_in_mind_view() -> bool {
    match LIVE.get().and_then(|s| s.lock().ok()) {
        Some(settings) => settings.minds_open_in_mind_view,
        None => load().minds_open_in_mind_view,
    }
}

/// Record where apps a mind opens should go. Reached from the mode menu's row and nothing else.
pub fn set_minds_open_in_mind_view(on: bool) -> Result<(), String> {
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            settings.minds_open_in_mind_view = on;
        }
        return persist(shared);
    }
    let mut settings = load();
    settings.minds_open_in_mind_view = on;
    save(&settings)
}

/// Shared handle for persisting settings from callbacks.
type SharedSettings = Arc<Mutex<UserSettings>>;

fn settings_path() -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    format!("{}/.config/yantrik/settings.yaml", home)
}

/// The auto-lock choices Settings cycles through, 0 meaning never. Each is a threshold the idle
/// watch reports (`yantrik_os` idle, #412), so each locks on time.
pub const AUTO_LOCK_CHOICES: &[i32] = &[30, 60, 120, 300, 600, 0];

/// A persisted auto-lock value as one of the choices. The file is anybody's to edit: a negative
/// value read as "never" while Settings said "30 seconds", and 7200 was shown but never reached.
/// Anything not offered is the default, five minutes.
pub fn auto_lock_choice(secs: i32) -> i32 {
    if AUTO_LOCK_CHOICES.contains(&secs) {
        secs
    } else {
        300
    }
}

/// The choice after `current` in the Settings cycle, back to the first after "never".
pub fn next_auto_lock(current: i32) -> i32 {
    let at = AUTO_LOCK_CHOICES.iter().position(|&c| c == current);
    at.map_or(AUTO_LOCK_CHOICES[0], |i| AUTO_LOCK_CHOICES[(i + 1) % AUTO_LOCK_CHOICES.len()])
}

/// Whether `secs` is one of the offered timeouts, refusing the rest by naming them.
///
/// Split out from `set_auto_lock_secs` so the refusal is testable without a settings file —
/// the write path takes its path from `HOME`, which no test in here touches.
fn check_auto_lock_choice(secs: i32) -> Result<(), String> {
    if AUTO_LOCK_CHOICES.contains(&secs) {
        Ok(())
    } else {
        let choices: Vec<String> = AUTO_LOCK_CHOICES.iter().map(|c| c.to_string()).collect();
        Err(format!(
            "{secs} is not an auto-lock timeout; the timeouts offered are {} (0 means never)",
            choices.join(", ")
        ))
    }
}

/// Set the idle lock to one of the offered timeouts, the same contract as `set_dnd_mode`:
/// `set_auto_lock` answers `settled`, so a failed write has to come back as an error rather
/// than as a setting that quietly didn't change. Only an offered value is taken — the idle
/// watcher trusts the number it is given, and the Settings row would have to show something
/// for a timeout nobody offered (#527).
pub fn set_auto_lock_secs(secs: i32) -> Result<(), String> {
    check_auto_lock_choice(secs)?;
    if let Some(shared) = LIVE.get() {
        if let Ok(mut settings) = shared.lock() {
            settings.auto_lock_secs = secs;
        }
        return persist(shared);
    }
    let mut settings = load();
    settings.auto_lock_secs = secs;
    save(&settings)
}

/// Load persisted settings (or defaults if missing/corrupt).
pub fn load() -> UserSettings {
    offered_choices(load_file())
}

/// A file from a build that offered amber or green opens on the soft blue, with the swatch that
/// is lit, the accent drawn and the next save all saying so.
fn offered_choices(mut settings: UserSettings) -> UserSettings {
    settings.accent_color = offered_accent(&settings.accent_color).to_string();
    // Migrate the look only. A wallpaper may be a personal photo or any former preset.
    if let Some(t) = crate::wire::theme::find(&settings.theme) {
        settings.theme.clone_from(&t.id);
    }
    settings
}

fn load_file() -> UserSettings {
    let path = settings_path();
    let read = crate::config_store::load(&path);
    // A file that is there and cannot be read counts as "off" for what is read aloud: nothing is spoken on a guess.
    let unreadable = read.is_err();
    match read.and_then(|v| v.ok_or_else(|| "No settings file".into()))
    {
        Ok(content) => serde_yaml::from_str(&content).unwrap_or_else(|e| {
            tracing::warn!("Corrupt settings.yaml, using defaults; original file preserved");
            UserSettings { answer_aloud: false, ..UserSettings::default() }
        }),
        Err(_) => {
            // Migrate from old theme.yaml if it exists
            let mut settings = UserSettings { answer_aloud: !unreadable, ..UserSettings::default() };
            let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
            let old_theme = format!("{}/.config/yantrik/theme.yaml", home);
            if let Ok(content) = std::fs::read_to_string(&old_theme) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("dark:") {
                        let val = trimmed.trim_start_matches("dark:").trim();
                        settings.dark_mode = val != "false";
                    } else if trimmed.starts_with("accent_color:") {
                        let val = trimmed
                            .trim_start_matches("accent_color:")
                            .trim()
                            .trim_matches('"');
                        settings.accent_color = offered_accent(val).to_string();
                    }
                }
                if save(&settings).is_ok() {
                    let _ = std::fs::remove_file(&old_theme);
                }
                tracing::info!("Migrated theme.yaml → settings.yaml");
            }
            settings
        }
    }
}

thread_local! { static STATUS_UI: std::cell::RefCell<Option<slint::Weak<App>>> = const { std::cell::RefCell::new(None) }; }
fn report(result: &Result<(), String>) {
    report_for(result, true);
}
fn report_for(result: &Result<(), String>, can_retry: bool) {
    STATUS_UI.with(|slot| {
        if let Some(ui) = slot.borrow().as_ref().and_then(|w| w.upgrade()) {
            ui.set_settings_save_error(result.is_err());
            ui.set_settings_save_can_retry(can_retry);
            ui.set_settings_save_status(match result {
                Ok(()) => "Changes saved on this device".into(),
                Err(e) => format!("Not saved: {e}").into(),
            });
        }
    });
    if result.is_err() {
        tracing::warn!("Preferences were not saved");
    }
}
fn validate_file<T: serde::de::DeserializeOwned>(path: &str) -> Result<(), String> {
    if let Some(raw) = crate::config_store::load(path)? {
        serde_yaml::from_str::<T>(&raw).map_err(|_|"Existing preferences have invalid values and were preserved. Repair the file and restart the shell.".to_string())?;
    }
    Ok(())
}
/// The whole of the durable write, against a named file and with nothing global in it.
///
/// Split out from `save` so the write can be tested for what it actually leaves on the disk.
/// Everything above it took the file path from `HOME` and reported the outcome to a status line,
/// which made "does this preference survive a restart" a question only a running shell could
/// answer — and the answer nobody had checked was do-not-disturb's.
fn save_to(path: &str, settings: &UserSettings) -> Result<(), String> {
    validate_file::<UserSettings>(path).and_then(|()| {
        serde_yaml::to_string(settings)
            .map_err(|_| "Cannot serialize preferences.".to_string())
            .and_then(|yaml| crate::config_store::save(path, &yaml))
    })
}
fn save(settings: &UserSettings) -> Result<(), String> {
    let result = save_to(&settings_path(), settings);
    report(&result);
    result
}
fn persist(shared: &SharedSettings) -> Result<(), String> {
    match shared.lock() {
        Ok(s) => save(&s),
        Err(_) => {
            let result = Err("Preference store unavailable".into());
            report(&result);
            result
        }
    }
}

fn unavailable_service(ui: &App, service: &str) {
    let status = "unavailable".into();
    let detail =
        "Connection adapter is not installed in this build. No account data has been synced."
            .into();
    match service {
        "google" => {
            ui.set_conn_google_status(status);
            ui.set_conn_google_detail(detail)
        }
        "spotify" => {
            ui.set_conn_spotify_status(status);
            ui.set_conn_spotify_detail(detail)
        }
        "facebook" => {
            ui.set_conn_facebook_status(status);
            ui.set_conn_facebook_detail(detail)
        }
        "instagram" => {
            ui.set_conn_instagram_status(status);
            ui.set_conn_instagram_detail(detail)
        }
        _ => {}
    }
}

/// Wire settings callbacks with persistence.
pub fn wire(ui: &App, ctx: &AppContext) {
    STATUS_UI.with(|slot| *slot.borrow_mut() = Some(ui.as_weak()));
    let settings = Arc::new(Mutex::new(load()));
    let initial = validate_file::<UserSettings>(&settings_path())
        .and_then(|()| validate_file::<ProviderStore>(&providers_path()));
    if initial.is_err() {
        report(&initial);
    }
    // Published before anything reads a preference out of it.
    let _ = LIVE.set(settings.clone());

    // The version on Settings → System. Nothing ever set this, so the row showed the Slint
    // property's own default, `0.1.0`, on every machine this OS has ever run on — a third
    // answer beside About's 0.3.0 and the BUILD marker's git describe.
    // In words in Settings; About keeps the exact string, for reporting a problem.
    ui.set_settings_version(yantrik_version::plain(yantrik_version::version()).into());

    // YANTRIK_AGENT_MODE wins over the file so an agent harness or a kiosk image can
    // force either face without rewriting a user's settings.
    let agent_mode = match std::env::var("YANTRIK_AGENT_MODE") {
        Ok(v) => matches!(v.trim(), "1" | "true" | "yes" | "on"),
        Err(_) => settings.lock().map(|s| s.agent_mode).unwrap_or(false),
    };
    ui.set_agent_mode(agent_mode);
    tracing::info!(mode = agent_mode, "Shell face selected");

    let ui_weak = ui.as_weak();
    let mode_settings = settings.clone();
    ui.on_set_agent_mode(move |value| {
        let Some(ui) = ui_weak.upgrade() else { return };
        ui.set_agent_mode(value);
        if let Ok(mut saved) = mode_settings.lock() {
            saved.agent_mode = value;
        }
        persist(&mode_settings);
    });

    // Dark mode toggle
    let ui_weak = ui.as_weak();
    let s = settings.clone();
    ui.on_toggle_dark_mode(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let new_val = !ui.get_settings_dark_mode();
        ui.set_settings_dark_mode(new_val);
        ui.global::<ThemeMode>().set_dark(new_val);
        crate::wire::theme::dark_mode_changed(&ui);
        if let Ok(mut st) = s.lock() {
            st.dark_mode = new_val;
        }
        persist(&s);
    });

    // Cycle accent color through the offered ones: soft blue → violet → pink → soft blue
    let ui_weak = ui.as_weak();
    let s = settings.clone();
    ui.on_cycle_accent_color(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let current = ui.get_settings_accent_color().to_string();
        let at = ACCENTS.iter().position(|(n, _)| *n == offered_accent(&current)).unwrap_or(0);
        let (next_name, next_idx) = ACCENTS[(at + 1) % ACCENTS.len()];
        ui.set_settings_accent_color(next_name.into());
        ui.global::<AccentPreset>().set_index(next_idx);
        if let Ok(mut st) = s.lock() {
            st.accent_color = next_name.to_string();
            st.accent_override = next_name.to_string();
        }
        crate::wire::theme::dark_mode_changed(&ui);
        persist(&s);
        tracing::info!("Accent color changed");
    });

    // Cycle tool permission: safe → standard → sensitive → safe
    let ui_weak = ui.as_weak();
    let s = settings.clone();
    ui.on_cycle_tool_permission(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let current = ui.get_settings_tool_permission().to_string();
        let next = match current.as_str() {
            "safe" => "standard",
            "standard" => "sensitive",
            _ => "safe",
        };
        ui.set_settings_tool_permission(next.into());
        if let Ok(mut st) = s.lock() {
            st.tool_permission = next.to_string();
        }
        persist(&s);
        tracing::info!("Tool permission level changed");
    });

    // Incognito mode toggle — intentionally NO persistence (resets on boot)
    let ui_weak = ui.as_weak();
    let bridge = ctx.bridge.clone();
    ui.on_toggle_incognito_mode(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let new_val = !ui.get_settings_incognito_mode();
        ui.set_settings_incognito_mode(new_val);
        bridge.set_incognito(new_val);
        tracing::info!(state = new_val, "Incognito mode toggled");
    });

    // Do Not Disturb toggle — persists across reboots
    let ui_weak = ui.as_weak();
    ui.on_toggle_dnd_mode(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let new_val = !ui.get_dnd_mode();
        ui.set_dnd_mode(new_val);
        // Through `set_dnd_mode`, which is also what the control surface writes with, so there
        // is one answer to what a persisted do-not-disturb is. A failure is dropped here on
        // purpose: this row has the save-status line under it, like every other row on the
        // screen, and a click has nowhere else to put an error.
        let _ = set_dnd_mode(new_val);
        tracing::info!(state = new_val, "Do Not Disturb toggled");
    });

    // Plain commands without AI (#1931): off, and the direct lane is never asked.
    let ui_weak = ui.as_weak();
    ui.on_toggle_plain_commands(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let new_val = !ui.get_plain_commands();
        ui.set_plain_commands(new_val);
        if let Some(shared) = LIVE.get() {
            if let Ok(mut st) = shared.lock() {
                st.plain_commands = new_val;
            }
            let _ = persist(shared);
        } else {
            let mut st = load();
            st.plain_commands = new_val;
            let _ = save(&st);
        }
        tracing::info!(state = new_val, "Plain commands without AI toggled");
    });

    // Answer aloud when I ask aloud (#2111): off, and nothing the person asks by voice is answered by voice. The reason it cannot
    // be (no voice, no sound output) is in the row.
    let ui_weak = ui.as_weak();
    ui.on_toggle_answer_aloud(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        // From the setting itself and not from the row; and the row shows what the setting is afterwards, whatever came of the press
        // (a note about the voice or the sound output stands beside it and never stands in for it).
        let new_val = !crate::aloud_shell::enabled();
        if crate::aloud_shell::set_enabled(new_val).is_err() {
            tracing::warn!("Answer aloud: the setting was not saved");
        }
        ui.set_answer_aloud(crate::aloud_shell::enabled());
        tracing::info!(state = crate::aloud_shell::enabled(), "Answer aloud toggled");
    });

    // The row is shown: the sound output is asked again, and the reason it cannot speak (if it cannot) is put in the row.
    let ui_weak = ui.as_weak();
    ui.on_aloud_shown(move || crate::aloud_shell::say_why_in_settings(ui_weak.clone()));

    // "Try it" beside the voice that speaks (#2111, 1b): one sentence, in the queue, by the voice that the row names.
    ui.on_try_aloud(|| {
        let _ = std::thread::Builder::new().name("yos-aloud-try".into()).spawn(crate::aloud_shell::try_it);
    });

    // Resident (experimental, #1946): off, and it is not listed, not started and nothing of it runs.
    let ui_weak = ui.as_weak();
    ui.on_toggle_resident(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let new_val = !ui.get_resident_on();
        ui.set_resident_on(new_val);
        if let Some(shared) = LIVE.get() {
            if let Ok(mut st) = shared.lock() {
                st.resident_on = new_val;
            }
            let _ = persist(shared);
        } else {
            let mut st = load();
            st.resident_on = new_val;
            let _ = save(&st);
        }
        crate::resident_host::switched(new_val);
        tracing::info!(state = new_val, "Resident (experimental) toggled");
    });

    // Cycle auto-lock timeout: 30s → 1m → 2m → 5m → 10m → never → 30s
    let ui_weak = ui.as_weak();
    let s = settings.clone();
    ui.on_cycle_auto_lock(move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let current = ui.get_settings_auto_lock_secs();
        let next = next_auto_lock(current);
        ui.set_settings_auto_lock_secs(next);
        if let Ok(mut st) = s.lock() {
            st.auto_lock_secs = next;
        }
        persist(&s);
        tracing::info!("Auto-lock timeout changed");
    });

    // Account adapters are not implemented. Never fabricate connection or sync results.
    for service in ["google", "spotify", "facebook", "instagram"] {
        unavailable_service(ui, service);
    }
    let weak = ui.as_weak();
    ui.on_connect_service(move |service| {
        if let Some(ui) = weak.upgrade() {
            unavailable_service(&ui, service.as_str());
        }
    });
    let weak = ui.as_weak();
    ui.on_sync_service(move |service| {
        if let Some(ui) = weak.upgrade() {
            unavailable_service(&ui, service.as_str());
        }
    });
    let weak = ui.as_weak();
    ui.on_disconnect_service(move |service| {
        if let Some(ui) = weak.upgrade() {
            unavailable_service(&ui, service.as_str());
        }
    });

    // Wallpaper changed: preset name or file path
    let ui_weak = ui.as_weak();
    let s = settings.clone();
    ui.on_wallpaper_changed(move |value| {
        let Some(ui) = ui_weak.upgrade() else { return };
        let wp = value.to_string();

        // For preset names, just store them
        if wp.is_empty() || WALLPAPER_PRESETS.contains(&wp.as_str()) {
            ui.set_wallpaper_path(value.clone());
            if let Ok(mut st) = s.lock() {
                st.wallpaper = wp.clone();
            }
            persist(&s);
            // The lock screen shows this wallpaper, blurred once now rather than live.
            crate::lock_wallpaper::refresh(&wp);
            tracing::info!("Wallpaper changed (preset)");
            return;
        }

        // For file paths, validate and load the image
        let path = std::path::Path::new(&wp);
        if path.exists() && path.is_file() {
            match slint::Image::load_from_path(path) {
                Ok(img) => {
                    ui.set_wallpaper_image(img);
                    ui.set_wallpaper_path(value.clone());
                    if let Ok(mut st) = s.lock() {
                        st.wallpaper = wp.clone();
                    }
                    persist(&s);
                    crate::lock_wallpaper::refresh(&wp);
                    tracing::info!("Wallpaper changed (custom image)");
                }
                Err(_) => {
                    tracing::warn!("Failed to load wallpaper image");
                    if let Ok(saved) = s.lock() {
                        ui.set_wallpaper_path(saved.wallpaper.clone().into());
                    }
                    report(&Err("This file could not be loaded as wallpaper.".into()));
                }
            }
        } else {
            tracing::warn!("Wallpaper file not found");
            if let Ok(saved) = s.lock() {
                ui.set_wallpaper_path(saved.wallpaper.clone().into());
            }
            report(&Err(
                "Wallpaper file not found. The saved wallpaper is unchanged.".into(),
            ));
        }
    });

    // Rename user
    let s = settings.clone();
    let bridge = ctx.bridge.clone();
    ui.on_rename_user(move |name| {
        let name = name.to_string().trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Ok(mut st) = s.lock() {
            st.user_name = name.clone();
        }
        persist(&s);
        bridge.rename_user(name.clone());
        tracing::info!("User renamed");
    });

    // Rename companion
    let s = settings.clone();
    let bridge = ctx.bridge.clone();
    ui.on_rename_companion(move |name| {
        let name = name.to_string().trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Ok(mut st) = s.lock() {
            st.companion_name = name.clone();
        }
        persist(&s);
        bridge.rename_companion(name.clone());
        tracing::info!("Companion renamed");
    });

    // Skill toggles are now handled by wire/skill_store.rs

    // ── AI Provider Management ──

    let providers = Arc::new(Mutex::new(ProviderStore::load()));
    // A provider chosen for the companion in Settings is the companion's from the start, every
    // start: it lives in providers.yaml, not in config.yaml, which is never rewritten (#524).
    if let Some(chosen) = providers.lock().ok().and_then(|s| s.primary().cloned()) {
        tracing::info!(provider = %chosen.provider_type, "The companion starts on the provider chosen in Settings");
        // The vault must be in place for the reload to read from; without it the read would be
        // refused as unanswered, and nothing would replay it.
        crate::provider_vault::install_for(&ctx.bridge);
        crate::wire::provider_panel::reload_primary_at_start(ui, &ctx.bridge, &chosen);
    }
    // Keys an older version left in providers.yaml move into the vault once it is open.
    crate::provider_vault::migrate_in_background(&ctx.bridge, providers.clone());
    let s = settings.clone();
    ui.on_retry_settings_save(move || {
        let _ = persist(&s);
    });
    let weak = ui.as_weak();
    let accent_settings = settings.clone();
    ui.on_choose_accent(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        if !ACCENTS.iter().any(|(n, _)| *n == name.as_str()) {
            return;
        }
        ui.set_settings_accent_color(name.clone());
        ui.global::<AccentPreset>()
            .set_index(accent_name_to_index(name.as_str()));
        if let Ok(mut saved) = accent_settings.lock() {
            saved.accent_color = name.to_string();
            saved.accent_override = name.to_string();
        }
        crate::wire::theme::dark_mode_changed(&ui);
        let _ = persist(&accent_settings);
    });

    // Theme cards and what choosing one does (wire/theme.rs).
    crate::wire::theme::wire(ui);

    // Push initial AI status + providers to UI
    {
        let ps = providers.lock().unwrap();
        push_providers_to_ui(ui, &ps);
        crate::wire::ai_status::refresh(ui, &ps);
    }

    // Settings search (sidebar category filtering)
    let all_cats: Vec<SettingsCategoryItem> = crate::config_store::setting_index::PAGES
        .iter()
        .enumerate()
        .map(|(id, label)| SettingsCategoryItem {
            icon: "".into(),
            label: (*label).into(),
            id: id as i32,
        })
        .collect();
    // Push initial categories
    ui.set_settings_categories(ModelRc::new(VecModel::from(all_cats.clone())));
    let ui_weak = ui.as_weak();
    ui.on_settings_search(move |query| {
        let Some(ui) = ui_weak.upgrade() else { return };
        let q = query.to_string().to_lowercase();
        if q.is_empty() {
            ui.set_settings_categories(ModelRc::new(VecModel::from(all_cats.clone())));
            return;
        }
        let matches = crate::config_store::search_categories(&q);
        let filtered: Vec<SettingsCategoryItem> = all_cats
            .iter()
            .filter(|cat| matches.contains(&cat.id))
            .cloned()
            .collect();
        ui.set_settings_categories(ModelRc::new(VecModel::from(filtered)));
    });

    wire_rest(ui, ctx, providers);
}

/// Remainder of the settings wiring, split out when `provider_preset` was
/// lifted to a shared function (now in `wire::provider_catalogue`).
fn wire_rest(ui: &App, ctx: &AppContext, providers: Arc<Mutex<ProviderStore>>) {
    // Presets, Connect, the model picker and Save live in their own module.
    crate::wire::provider_panel::wire(ui, ctx, providers.clone());

    // Delete provider: its vault entry goes with it. A shut vault refuses, so the key is not
    // left behind with the provider gone from the list.
    let ui_weak = ui.as_weak();
    let ps = providers.clone();
    let accounts_bridge = ctx.bridge.clone();
    ui.on_delete_provider(move |id| {
        let id = id.to_string();
        let accounts_bridge = accounts_bridge.clone();
        tracing::info!(id = %id, "Deleting provider");
        let (ui_weak, ps) = (ui_weak.clone(), ps.clone());
        std::thread::spawn(move || {
            let outcome = remove_provider(&ps, &id);
            // The account is gone from the list the gateway reads now, not at the next restart.
            crate::ai_accounts::shared::sharing_changed(accounts_bridge);
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                let Some(ui) = ui_weak.upgrade() else { return };
                if let Err(sentence) = &outcome {
                    ui.set_settings_provider_test_result(sentence.clone().into());
                }
                if let Ok(store) = ps.lock() {
                    push_providers_to_ui(&ui, &store);
                    crate::wire::ai_status::refresh(&ui, &store);
                }
            });
        });
    });

    // Test existing provider
    let ui_weak = ui.as_weak();
    let ps = providers.clone();
    ui.on_test_provider(move |id| {
        let id_str = id.to_string();
        tracing::info!(id = %id_str, "Testing provider");

        let entry = {
            let store = ps.lock().unwrap();
            store.entries.iter().find(|e| e.id == id_str).cloned()
        };

        if let Some(entry) = entry {
            let weak = ui_weak.clone();
            let ps2 = ps.clone();
            std::thread::spawn(move || {
                // A shut vault is a refusal: nothing is sent with an empty key.
                let result = match entry.resolve_key() {
                    Ok(key) => test_provider_connection(&entry.base_url, key.as_deref(), &entry.auth_type),
                    Err(why) => TestResult { success: false, message: why.to_use(&entry.name), latency_ms: 0, models: Vec::new() },
                };
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    if let Some(ui) = weak.upgrade() {
                        // Update the provider status in the store
                        if let Ok(mut store) = ps2.lock() {
                            if let Some(e) = store.entries.iter_mut().find(|e| e.id == id_str) {
                                // We don't store status in the YAML, just push to UI
                            }
                            push_providers_to_ui_with_test(&ui, &store, &result);
                        }
                        ui.set_settings_provider_test_result(if result.success {
                            "success".into()
                        } else {
                            result.message.clone().into()
                        });
                    }
                });
            });
        }
    });

    // Set primary provider
    let ui_weak = ui.as_weak();
    let ps = providers.clone();
    let bridge = ctx.bridge.clone();
    // "Use for the companion": chosen in providers.yaml, and the companion switched to it now.
    // Before this, the choice only changed the list and the card, and the companion went on
    // answering from what it had: a card naming a provider nothing used. An empty id returns the
    // companion to the machine's own address in config.yaml.
    ui.on_set_primary_provider(move |id| {
        let id = id.to_string();
        tracing::info!(id = %id, "Choosing the companion's provider");
        let Ok(mut store) = ps.lock() else { return };
        let before = store.clone();
        for e in &mut store.entries {
            e.is_primary = !id.is_empty() && e.id == id;
        }
        // Nothing here asks the vault: the key is read on a thread of its own by the reload.
        if store.save().is_err() {
            *store = before;
            return;
        }
        let Some(ui) = ui_weak.upgrade() else { return };
        match store.primary().cloned() {
            Some(chosen) => {
                if !chosen.model.is_empty() {
                    ui.set_settings_llm_api_model(chosen.model.clone().into());
                }
                crate::wire::provider_panel::reload_primary_telling(&ui, &bridge, &chosen);
            }
            None => {
                // config.yaml's own address and model, never Settings' model field: choosing the
                // provider that was just removed overwrote that with its model.
                crate::provider_handoff::companion::put_back_on_config(&bridge);
            }
        }
        push_providers_to_ui(&ui, &store);
        crate::wire::ai_status::refresh(&ui, &store);
    });

    // Select model
    let ui_weak = ui.as_weak();
    let ui_weak_sm = ui.as_weak();
    let ps_sm = providers.clone();
    let bridge_sm = ctx.bridge.clone();
    ui.on_select_model(move |model_id| {
        let id = model_id.to_string();
        tracing::info!(model = %id, "Model selected — reloading LLM");

        // Update the UI to show the selected model as active
        if let Some(ui) = ui_weak_sm.upgrade() {
            let models = ui.get_settings_available_models();
            let updated: Vec<AIModelData> = (0..models.row_count())
                .filter_map(|i| {
                    let mut m = models.row_data(i)?;
                    m.is_active = m.id.to_string() == id;
                    Some(m)
                })
                .collect();
            ui.set_settings_available_models(ModelRc::new(VecModel::from(updated)));
            // Update the active model display
            ui.set_settings_llm_api_model(id.clone().into());
        }

        // Save the choice on the primary provider, then hot-reload onto it.
        let primary = if let Ok(mut store) = ps_sm.lock() {
            let before = store.clone();
            if let Some(p) = store.entries.iter_mut().find(|e| e.is_primary) {
                p.model = id.clone();
            }
            if store.save().is_err() {
                *store = before;
            }
            store.primary().cloned()
        } else {
            None
        };

        if let Some(provider) = primary {
            if let Some(ui) = ui_weak_sm.upgrade() {
                crate::wire::provider_panel::reload_primary_telling(&ui, &bridge_sm, &provider);
            }
            // Push fresh AI status with new online state
            if let (Some(ui), Ok(store)) = (ui_weak_sm.upgrade(), ps_sm.lock()) {
                crate::wire::ai_status::refresh(&ui, &store);
                push_providers_to_ui(&ui, &store);
            }
        } else {
            tracing::warn!("No primary provider configured — cannot reload LLM");
        }
    });

    // Refresh models — fetches from primary provider
    let ui_weak = ui.as_weak();
    let ps = providers.clone();
    ui.on_refresh_models(move || {
        tracing::info!("Refreshing model list");
        let primary = {
            let store = ps.lock().unwrap();
            store.entries.iter().find(|e| e.is_primary).cloned()
        };

        if let Some(provider) = primary {
            let weak = ui_weak.clone();
            std::thread::spawn(move || {
                let key = match provider.resolve_key() {
                    Ok(key) => key,
                    Err(why) => {
                        let sentence = why.to_use(&provider.name);
                        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.set_settings_provider_test_result(sentence.into());
                            }
                        });
                        return;
                    }
                };
                let models = fetch_models(&provider.base_url, key.as_deref(), &provider.auth_type, &provider.model);
                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                    if let Some(ui) = weak.upgrade() {
                        let model_data: Vec<AIModelData> = models
                            .into_iter()
                            .map(|m| AIModelData {
                                id: m.id.into(),
                                name: m.name.into(),
                                tier: m.tier.into(),
                                param_count: m.param_count.into(),
                                context_length: m.context_length.into(),
                                is_active: m.is_active,
                                is_local: m.is_local,
                            })
                            .collect();
                        ui.set_settings_available_models(ModelRc::new(VecModel::from(model_data)));
                        tracing::info!(
                            count = ui.get_settings_available_models().row_count(),
                            "Models refreshed"
                        );
                    }
                });
            });
        }
    });
}

/// Take the provider `id` out of the saved list and its key out of the vault. The vault goes
/// first, because a shut vault refuses and the key would otherwise stay behind unreachable; a
/// vault that is open but fails is logged and the provider is removed all the same. The sentence
/// returned is for the person.
fn remove_provider(providers: &Arc<Mutex<ProviderStore>>, id: &str) -> Result<(), String> {
    remove_provider_with(providers, id, crate::provider_vault::current(), &mut |s| s.save())
}

/// [`remove_provider`], with the vault and the way the file is written given.
pub(crate) fn remove_provider_with(
    providers: &Arc<Mutex<ProviderStore>>,
    id: &str,
    vault: Option<Arc<dyn crate::provider_vault::KeyVault>>,
    save: &mut dyn FnMut(&mut ProviderStore) -> Result<(), String>,
) -> Result<(), String> {
    // Not beside a migration pass: one that copied this entry's key would keep it in the vault
    // after the entry is gone (`provider_vault::key_writes`).
    let _writing = crate::provider_vault::key_writes();
    let entry = providers
        .lock()
        .map_err(|_| "The providers could not be read just now.".to_string())?
        .entries
        .iter()
        .find(|e| e.id == id)
        .cloned();
    let Some(entry) = entry else { return Ok(()) };
    // The vault is asked without the list locked: it can take a while to answer.
    if entry.vault_key_id().is_some() {
        let vault = vault.ok_or("The credential vault is not ready yet. Try again in a moment.")?;
        match crate::provider_vault::forget(&*vault, &entry) {
            Ok(()) => {}
            Err(crate::provider_vault::KeyError::Locked) => {
                return Err(format!("{} was not removed: the credential vault is locked. Unlock it, then remove it again.", entry.name));
            }
            Err(_) => tracing::warn!("a provider's vault entry could not be removed; removing the provider anyway"),
        }
    }
    let mut store = providers.lock().map_err(|_| "The providers could not be read just now.".to_string())?;
    let before = store.clone();
    store.entries.retain(|e| e.id != id);
    if let Err(why) = save(&mut store) {
        *store = before;
        return Err(format!("{} was not removed: {why}", entry.name));
    }
    Ok(())
}

/// Back-compat: load theme preference (delegates to full settings).
pub fn load_theme_preference() -> bool {
    load().dark_mode
}

// ──────────────────────────────────────────────────────────────
// Provider Store — YAML-persisted provider list
// ──────────────────────────────────────────────────────────────

pub(crate) fn providers_path() -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    format!("{}/.config/yantrik/providers.yaml", home)
}

/// A single AI provider entry persisted to YAML.
#[derive(Clone, Serialize, Deserialize)]
pub struct ProviderStoreEntry {
    pub id: String,
    pub name: String,
    #[serde(default = "default_provider_type")]
    pub provider_type: String,
    pub base_url: String,
    /// The key, in memory only: one just typed, or one resolved for a reader. Never written to
    /// the file; `ProviderStore::save` moves it into the credential vault first
    /// (`provider_vault`).
    #[serde(skip)]
    pub api_key: Option<String>,
    /// Where the vault keeps the key: `vault:saved:<id>`. This, and not the key, is what the
    /// file holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_ref: Option<String>,
    /// A key an older version left in the file as `api_key:`. Read so it is not lost, kept until
    /// the vault is open, then moved by `provider_vault::migrate`. Nothing new is written here
    /// except by the installer, which has no vault to write to yet.
    #[serde(rename = "api_key", default, skip_serializing_if = "Option::is_none")]
    pub unmigrated_key: Option<String>,
    #[serde(default = "default_auth_type")]
    pub auth_type: String,
    #[serde(default)]
    pub is_primary: bool,
    #[serde(default)]
    pub is_fallback: bool,
    /// The model this provider runs, as the person picked it from the
    /// provider's own list. Empty (and absent from older files) until then;
    /// the companion falls back to the catalogue's default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

// By hand, so a key never reaches a log through `{:?}`.
impl std::fmt::Debug for ProviderStoreEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = |k: &Option<String>| k.as_ref().map(|_| "<redacted>");
        f.debug_struct("ProviderStoreEntry")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("provider_type", &self.provider_type)
            .field("base_url", &crate::runs_on::identity::shown_host(&self.base_url))
            .field("api_key", &held(&self.api_key))
            .field("api_key_ref", &self.api_key_ref)
            .field("unmigrated_key", &held(&self.unmigrated_key))
            .field("is_primary", &self.is_primary)
            .field("model", &self.model)
            .finish()
    }
}

fn default_provider_type() -> String {
    "custom".into()
}
fn default_auth_type() -> String {
    "bearer".into()
}

/// Manages the list of AI providers.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderStore {
    #[serde(default)]
    pub entries: Vec<ProviderStoreEntry>,
}

impl ProviderStore {
    pub fn load() -> Self {
        let path = providers_path();
        match crate::config_store::load(&path)
            .and_then(|v| v.ok_or_else(|| "No provider file".into()))
        {
            Ok(content) => serde_yaml::from_str(&content).unwrap_or_else(|e| {
                tracing::warn!("Corrupt providers.yaml, using empty; original file preserved");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Write the list. A key held in memory goes into the credential vault first, verified by
    /// reading it back, and the file gets its reference; a shut or silent vault refuses the whole
    /// save, with the file untouched. Keys an older version left in the file are written back as
    /// they were until `provider_vault::migrate` moves them.
    pub fn save(&mut self) -> Result<(), String> {
        let result = self.save_at(&providers_path());
        report_for(&result, false);
        result
    }

    pub(crate) fn save_at(&mut self, path: &str) -> Result<(), String> {
        crate::provider_live::intact(path)?; // a file with a mistake in it: say so before the vault is touched
        if self.has_unkept_keys() {
            self.keep_keys(&*crate::provider_vault::current().ok_or("The credential vault is not ready yet. Try again in a moment.")?).map_err(|e| e.to_string())?;
        }
        validate_file::<Self>(path).and_then(|()| {
            serde_yaml::to_string(self)
                .map_err(|_| "Cannot serialize providers.".into())
                .and_then(|yaml| crate::config_store::save(path, &yaml))
        })
    }

    pub fn primary(&self) -> Option<&ProviderStoreEntry> {
        self.entries.iter().find(|e| e.is_primary)
    }
}

/// Generate a short unique ID.
pub(crate) fn uuid_short() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    format!("{:x}", ts & 0xFFFFFFFF)
}

/// Push provider list to UI.
pub(crate) fn push_providers_to_ui(ui: &App, store: &ProviderStore) {
    crate::wire::runs_on_card::set_saved(ui, store.entries.iter().map(|e| e.base_url.clone()).collect());
    let items: Vec<AIProviderData> = store
        .entries
        .iter()
        .map(|e| AIProviderData {
            id: e.id.clone().into(),
            name: e.name.clone().into(),
            provider_type: e.provider_type.clone().into(),
            base_url: shown_address(&e.base_url).into(),
            status: "connected".into(), // default — will be updated by test
            is_primary: e.is_primary,
            is_fallback: e.is_fallback,
            latency_ms: -1,
            error_message: SharedString::default(),
        })
        .collect();
    ui.set_settings_ai_providers(ModelRc::new(VecModel::from(items)));
}

/// A saved provider's address as its row draws it: without the sign-in details, query or
/// fragment that can carry a key (`place::address_of`). The form keeps the address as saved.
fn shown_address(base_url: &str) -> String {
    match yantrik_app_runtime::place::address_of(base_url) {
        shown if shown.is_empty() && !base_url.trim().is_empty() => "Address not shown, as it may hold sign-in details".to_string(),
        shown => shown,
    }
}

/// Push provider list with test result applied.
fn push_providers_to_ui_with_test(ui: &App, store: &ProviderStore, result: &TestResult) {
    let items: Vec<AIProviderData> = store
        .entries
        .iter()
        .map(|e| AIProviderData {
            id: e.id.clone().into(),
            name: e.name.clone().into(),
            provider_type: e.provider_type.clone().into(),
            base_url: shown_address(&e.base_url).into(),
            status: if result.success {
                "connected".into()
            } else {
                "error".into()
            },
            is_primary: e.is_primary,
            is_fallback: e.is_fallback,
            latency_ms: result.latency_ms,
            error_message: if result.success {
                SharedString::default()
            } else {
                result.message.clone().into()
            },
        })
        .collect();
    ui.set_settings_ai_providers(ModelRc::new(VecModel::from(items)));
}

/// Push AI status derived from provider store + bridge state.

// ──────────────────────────────────────────────────────────────
// Provider testing + model fetching
// ──────────────────────────────────────────────────────────────

pub(crate) struct TestResult {
    pub success: bool,
    pub message: String,
    pub latency_ms: i32,
    /// What the provider listed, when it answered.
    pub models: Vec<ListedModel>,
}

/// Test a provider connection: list its models (`provider_models`), which
/// checks the key on the way. The message is a sentence for the person,
/// never carrying the key.
///
/// Shared with onboarding (`wire::ai_onboarding`) so first boot validates a
/// provider the same way Settings does, instead of simulating a result.
pub(crate) fn test_provider_connection(
    base_url: &str,
    api_key: Option<&str>,
    auth_type: &str,
) -> TestResult {
    let start = std::time::Instant::now();
    let listed = list_models(base_url, api_key, auth_type);
    let latency_ms = start.elapsed().as_millis() as i32;
    match listed {
        Ok(models) => TestResult {
            success: true,
            message: format!("{} models", models.len()),
            latency_ms,
            models,
        },
        Err(e) => TestResult { success: false, message: e.to_string(), latency_ms: -1, models: Vec::new() },
    }
}

/// A model entry from the provider API.
struct FetchedModel {
    id: String,
    name: String,
    tier: String,
    param_count: String,
    context_length: String,
    is_active: bool,
    is_local: bool,
}

/// The primary's models for the MODELS list, `active` marked. Empty when the
/// provider cannot be listed; the reason is logged by `list_models`.
fn fetch_models(base_url: &str, api_key: Option<&str>, auth_type: &str, active: &str) -> Vec<FetchedModel> {
    let local = base_url.contains("localhost") || base_url.contains("127.0.0.1");
    list_models(base_url, api_key, auth_type)
        .unwrap_or_default()
        .into_iter()
        .map(|m| FetchedModel {
            tier: detect_tier(&m.id),
            param_count: format_param_count(m.size_bytes),
            context_length: String::new(),
            is_active: m.id == active,
            is_local: local || m.size_bytes > 0,
            id: m.id,
            name: m.name,
        })
        .collect()
}

/// Public wrapper for tier detection (used by system_monitor.rs).
pub fn detect_tier_from_name(name: &str) -> String {
    detect_tier(name)
}

/// Detect model tier from name (matches capability.rs logic).
fn detect_tier(name: &str) -> String {
    let lower = name.to_lowercase();

    // Try to extract parameter count like "0.8b", "3b", "27b", "70b"
    if let Some(b) = extract_param_billions(&lower) {
        if b <= 1.5 {
            return "Tiny".into();
        }
        if b <= 4.0 {
            return "Small".into();
        }
        if b <= 14.0 {
            return "Medium".into();
        }
        return "Large".into();
    }

    // Name-based heuristics
    if lower.contains("gpt-4") || lower.contains("claude") || lower.contains("opus") {
        "Large".into()
    } else if lower.contains("gpt-3.5") || lower.contains("sonnet") || lower.contains("haiku") {
        "Medium".into()
    } else {
        String::new()
    }
}

/// Extract parameter count in billions from model name (e.g. "qwen3.5:27b" → 27.0).
fn extract_param_billions(name: &str) -> Option<f64> {
    // Look for patterns like "0.8b", "3b", "27b-", "70b:"
    let bytes = name.as_bytes();
    let len = bytes.len();
    for i in 0..len {
        if bytes[i] == b'b' && (i + 1 >= len || !bytes[i + 1].is_ascii_alphanumeric()) {
            // Walk backwards to find the number
            let mut end = i;
            let mut start = end;
            while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
                start -= 1;
            }
            if start < end {
                if let Ok(val) = name[start..end].parse::<f64>() {
                    if val > 0.0 && val < 10000.0 {
                        return Some(val);
                    }
                }
            }
        }
    }
    None
}

/// Format byte size to parameter count string.
fn format_param_count(size_bytes: u64) -> String {
    if size_bytes == 0 {
        return String::new();
    }
    let gb = size_bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{:.1}GB", gb)
    } else {
        let mb = size_bytes as f64 / 1_048_576.0;
        format!("{:.0}MB", mb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved provider's row draws its address without the sign-in details, query or fragment
    /// (review of #844): `push_providers_to_ui` and `push_providers_to_ui_with_test` both use this.
    #[test]
    fn a_saved_provider_row_never_draws_its_key() {
        for url in crate::runs_on::tests::HOSTILE_URLS {
            crate::runs_on::tests::assert_clean(url, &shown_address(url));
        }
        assert_eq!(shown_address("https://user:pw@aig.example/v1?api-key=x#f"), "https://aig.example/v1");
        assert_eq!(shown_address("https://user:p/w@aig.example/v1"), "Address not shown, as it may hold sign-in details");
        assert_eq!(shown_address("http://127.0.0.1:11434"), "http://127.0.0.1:11434");
        assert_eq!(shown_address(""), "");
        let code = include_str!("settings.rs");
        assert_eq!(code.matches("base_url: e.base_url.clone().into()").count(), 1, "only this line, in this test, names it");
    }

    /// #1759, #2039: the nightly image carries Yantrik Mind, and carrying it is not choosing it. Which
    /// mind is the default is `default_mind::default_for`'s to say; here a person who chose gets what
    /// they chose, and one who did not gets whatever that says.
    #[test]
    fn a_person_who_never_chose_a_mind_prefers_the_default_and_one_who_chose_gets_theirs() {
        assert_eq!(preference("", "mind"), "mind");
        assert_eq!(preference("", "hermes"), "hermes");
        // A settings file from before the field existed is a person who never chose.
        let old: UserSettings = serde_yaml::from_str("dark_mode: true\n").unwrap();
        assert_eq!(preference(&old.preferred_mind, "hermes"), "hermes");
        assert_eq!(preference("mind", "hermes"), "mind", "a person who chose it still gets it");
    }

    #[test]
    fn a_saved_choice_wins_over_the_default_the_built_in_included() {
        for chosen in ["companion", "mind", "pi", "deepseek", "hermes", "somebodys-own"] {
            for default in ["mind", "hermes"] {
                assert_eq!(preference(chosen, default), chosen, "the default never overrides a choice");
            }
        }
    }

    #[test]
    fn a_providers_file_from_before_models_still_loads() {
        let old = "entries:\n- id: openai-1a2b\n  name: OpenAI\n  provider_type: openai\n  base_url: https://api.openai.com/v1\n  api_key: sk-1\n  auth_type: bearer\n  is_primary: true\n  is_fallback: false\n";
        let store: ProviderStore = serde_yaml::from_str(old).expect("an old file loads");
        let primary = store.primary().expect("primary");
        assert_eq!(primary.model, "", "no model was ever chosen");
        assert_eq!(primary.unmigrated_key.as_deref(), Some("sk-1"), "an older file's key is read, to be moved to the vault");
    }

    #[test]
    fn a_chosen_model_survives_the_write_and_the_reload() {
        let mut store: ProviderStore = serde_yaml::from_str(
            "entries:\n- id: openrouter-1\n  name: OpenRouter\n  base_url: https://openrouter.ai/api/v1\n  is_primary: true\n",
        )
        .unwrap();
        store.entries[0].model = "anthropic/claude-sonnet-5-5".into();
        let yaml = serde_yaml::to_string(&store).unwrap();
        let back: ProviderStore = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(back.entries[0].model, "anthropic/claude-sonnet-5-5");
        // An entry with no model writes no model line, as older files had none.
        store.entries[0].model.clear();
        assert!(!serde_yaml::to_string(&store).unwrap().contains("model"));
    }

    #[test]
    fn an_auto_lock_value_nobody_offered_is_the_default_and_every_offer_cycles() {
        for offered in AUTO_LOCK_CHOICES {
            assert_eq!(auto_lock_choice(*offered), *offered);
        }
        for edited in [-1, 1, 45, 7200, i32::MAX] {
            assert_eq!(auto_lock_choice(edited), 300, "{edited} read from the file");
        }
        assert_eq!(
            [30, 60, 120, 300, 600, 0].map(next_auto_lock),
            [60, 120, 300, 600, 0, 30],
            "30 s, 1, 2, 5, 10 min, never, and round"
        );
    }
    /// A new install and a reset start on the lake; a saved choice is never replaced by it, and
    /// the others stay in the picker, the lake first.
    #[test]
    fn the_lake_is_the_default_wallpaper_and_a_saved_choice_is_never_overwritten() {
        assert_eq!(UserSettings::default().wallpaper, "lake", "a reset or a new install");
        assert_eq!(WALLPAPER_PRESETS[0], "lake", "the picker shows it first");
        for old in ["serenity", "first-light", "nightfall", "aurora", "sunset", "ocean", "nebula"] {
            assert!(WALLPAPER_PRESETS.contains(&old), "{old} stays selectable");
        }
        // A settings file that has a wallpaper keeps it, whatever the default is now.
        for chosen in ["serenity", "sunset", "", "/home/p/Pictures/mine.jpg"] {
            let saved: UserSettings = serde_yaml::from_str(&format!("wallpaper: \"{chosen}\"\n")).expect("parses");
            assert_eq!(saved.wallpaper, chosen, "a saved choice survives a load");
        }
        // One with no wallpaper in it (never chosen: a new install) gets the lake; no theme gets Lake.
        let fresh: UserSettings = serde_yaml::from_str("dark_mode: true\n").expect("parses");
        assert_eq!((fresh.wallpaper.as_str(), fresh.theme.as_str()), ("lake", "midnight"));
        assert!(!fresh.theme_chosen, "nothing was chosen, so the machine's files are left alone at start");
    }

    #[test]
    fn upgrading_a_look_does_not_choose_a_wallpaper() {
        for (old, mapped) in [("first-light", "midnight"), ("lake", "midnight"), ("nightfall", "dusk"), ("bridge", "graphite")] {
            let saved: UserSettings = serde_yaml::from_str(&format!("theme: {old}\nwallpaper: /home/user/Pictures/mine.png\n")).unwrap();
            let loaded = offered_choices(saved);
            assert_eq!(loaded.theme, mapped);
            assert_eq!(loaded.wallpaper, "/home/user/Pictures/mine.png");
        }
    }

    /// Choosing a theme brings its dark flag, accent and wallpaper and saves with them.
    #[test]
    fn a_chosen_theme_is_what_the_settings_file_says_after() {
        let night = crate::wire::theme::find("nightfall").expect("ships");
        let mut settings = UserSettings::default();
        settings.theme = night.id.clone();
        settings.dark_mode = night.dark;
        settings.accent_color = night.accent.clone();
        settings.wallpaper = night.wallpaper.clone();
        let back: UserSettings = serde_yaml::from_str(&serde_yaml::to_string(&settings).unwrap()).unwrap();
        assert_eq!((back.theme.as_str(), back.accent_color.as_str(), back.wallpaper.as_str()), ("dusk", "cyan", "nightfall"));
    }

    use std::path::{Path, PathBuf};

    /// A settings file of our own, in a directory of its own, so the preference store's
    /// per-path bookkeeping never sees two tests through one file.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "yantrik-settings-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        dir.join("settings.yaml")
    }

    fn reload(path: &Path) -> UserSettings {
        let raw = std::fs::read_to_string(path).expect("the settings file is on the disk");
        serde_yaml::from_str(&raw).expect("the settings file parses")
    }

    /// Do-not-disturb has to come back after a restart, which means it has to be in the file.
    ///
    /// The audit that found this ran `grep dnd ~/.config/yantrik/settings.yaml` straight after a
    /// toggle that had answered `settled: true`, and read back `dnd_mode: false`. So this is the
    /// same check: write the preferences the way the shell writes them, read the bytes off the
    /// disk, and load them again. Both directions, because releasing the hold has to stick too —
    /// a file that merely lost the key would come up quiet on a machine somebody had unmuted.
    #[test]
    fn do_not_disturb_survives_the_write_and_the_reload() {
        let path = scratch("roundtrip");
        let name = path.to_string_lossy().to_string();

        let mut settings = UserSettings::default();
        assert!(
            !settings.dnd_mode,
            "a machine nobody has told anything comes up able to interrupt"
        );

        settings.dnd_mode = true;
        settings.pinned_apps = vec!["notes".to_string()];
        save_to(&name, &settings).expect("the settings file is written");

        let raw = std::fs::read_to_string(&path).expect("the settings file is on the disk");
        assert!(
            raw.contains("dnd_mode: true"),
            "the durable copy says nothing about do-not-disturb:\n{raw}"
        );
        let back = reload(&path);
        assert!(back.dnd_mode, "do-not-disturb did not survive the reload");
        assert_eq!(
            back.pinned_apps,
            vec!["notes".to_string()],
            "the neighbouring preferences were rewritten by the do-not-disturb write"
        );

        let mut released = back;
        released.dnd_mode = false;
        save_to(&name, &released).expect("the settings file is written again");
        let raw = std::fs::read_to_string(&path).expect("the settings file is on the disk");
        assert!(
            raw.contains("dnd_mode: false"),
            "releasing the hold left the file saying nothing:\n{raw}"
        );
        assert!(!reload(&path).dnd_mode, "the release did not survive the reload");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A write that cannot happen comes back as an error, not as a preference that quietly did
    /// not change.
    ///
    /// This is the half that `set_do_not_disturb` needs: it answers `settled`, which is a promise
    /// about the disk, so it has to be able to fail. A read-only settings file is the ordinary way
    /// this happens — the shell preserves it rather than replacing it.
    #[test]
    fn a_settings_file_that_cannot_be_written_is_reported_not_swallowed() {
        use std::os::unix::fs::PermissionsExt;

        let path = scratch("readonly");
        let name = path.to_string_lossy().to_string();
        let mut settings = UserSettings::default();
        save_to(&name, &settings).expect("the settings file is written once");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444))
            .expect("the settings file can be made read-only");

        settings.dnd_mode = true;
        let err = save_to(&name, &settings)
            .expect_err("a read-only settings file must not report a successful write");
        assert!(!err.is_empty(), "the failure has to say something");
        assert!(
            !reload(&path).dnd_mode,
            "the file changed after a write that reported failure"
        );

        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Amber and green were accents once; a file that still says either loads as the soft blue,
    /// and the accents still offered load as themselves.
    #[test]
    fn a_retired_accent_loads_as_the_soft_blue() {
        for (saved, loaded) in [("amber", "cyan"), ("green", "cyan"), ("purple", "purple"), ("pink", "pink"), ("cyan", "cyan")] {
            let file: UserSettings = serde_yaml::from_str(&format!("accent_color: {saved}")).expect("parses");
            assert_eq!(offered_choices(file).accent_color, loaded, "{saved}");
        }
    }

    /// A settings file written before the preference existed opens with notifications audible.
    #[test]
    fn a_settings_file_with_no_do_not_disturb_reads_as_released() {
        let settings: UserSettings = serde_yaml::from_str("dark_mode: true\naccent_color: cyan\n")
            .expect("an older settings file parses");
        assert!(!settings.dnd_mode);
    }

    /// And something puts it back on the window at boot, which is the other half of persisting it.
    ///
    /// Read from the source because there is no second reader: every toast decision asks the
    /// window for `dnd_mode`, so deleting this one line in `AppContext::init` would take the
    /// preference away again with every test in this file still passing.
    #[test]
    fn do_not_disturb_is_restored_when_the_shell_starts() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app_context.rs");
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let restores = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .any(|l| l.contains("set_dnd_mode(") && l.contains("user_settings.dnd_mode"));
        assert!(
            restores,
            "nothing in {} puts the saved do-not-disturb back on the window at start. \
             Persisting it is only half of the fix; without this the file is written and \
             never read.",
            path.display()
        );
    }

    /// The idle lock is a security decision, so a caller gets only the timeouts Settings offers
    /// and the rest are refused by naming them: 45 seconds was never measured against the idle
    /// watch, and a timeout the Settings row cannot show is one the file should not hold (#527).
    #[test]
    fn the_idle_lock_takes_every_offered_timeout_and_refuses_the_rest() {
        for &secs in AUTO_LOCK_CHOICES {
            check_auto_lock_choice(secs)
                .unwrap_or_else(|e| panic!("{secs} is offered and must be taken: {e}"));
        }
        for secs in [45, -1, 1, 7200, 30000] {
            let err = check_auto_lock_choice(secs).expect_err("a timeout nobody offered must be refused");
            assert!(err.contains("30, 60"), "the refusal must list the choices: {err}");
            assert!(err.contains("never"), "the refusal must say what 0 means: {err}");
        }
    }

    /// The refusal happens before the disk. `set_auto_lock` answers `settled` through this
    /// function, so a refused value must not be written on the way to saying no.
    #[test]
    fn the_idle_lock_refuses_before_touching_the_settings_file() {
        let err = set_auto_lock_secs(45).expect_err("45 is not an offered timeout");
        assert_eq!(err, check_auto_lock_choice(45).unwrap_err());
    }

    /// `0` means never, and it is the value that matters most for "did the lock actually go
    /// off" — it has to survive the file rather than read back as the five-minute default.
    #[test]
    fn the_never_timeout_survives_the_write_and_the_reload() {
        let path = scratch("auto-lock-never");
        let name = path.to_string_lossy().to_string();

        let mut settings = UserSettings::default();
        settings.auto_lock_secs = 0;
        save_to(&name, &settings).expect("the settings file is written");

        let raw = std::fs::read_to_string(&path).expect("the settings file is on the disk");
        assert!(
            raw.contains("auto_lock_secs: 0"),
            "the durable copy says nothing about the idle lock:\n{raw}"
        );
        assert_eq!(reload(&path).auto_lock_secs, 0, "never did not survive the reload");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
