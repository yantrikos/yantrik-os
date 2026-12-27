//! Which mind is the default, and how it is set up.
//!
//! Yantrik Mind is the default mind of a new machine (Pranab, 26 December 2026, #2039); until then
//! it was Hermes (13 October 2026: "Until mind is ready we can have Hermes as default"). Nobody is
//! switched: [`default_for`] is the one rule, and every place that needs the default asks
//! [`which`] (or [`which_in`]), which reads the facts from this machine and applies it.
//!
//! What this file decides:
//! - **Which mind is the default** ([`default_for`]): the Mind on a machine that has it and where
//!   nobody has chosen, used or begun anything else; Hermes everywhere else.
//! - **When the install starts by itself.** Once, after the first run's model step, through the
//!   same job Settings → Minds runs (`crate::wire::harness::install`): no second installer.
//!   A restart in the middle starts it once more (the installer is idempotent), and that is the
//!   only retry: a failure after it waits for Install again. The Mind is on the disc and
//!   downloads nothing, so it needs no internet and no announcement; Hermes needs both.
//! - **When the conversation moves to it.** Only once its three proofs have passed, which the
//!   installer records by writing `installed` (harnesses/lib/install/common.sh, #758). It
//!   attaches during the install, before memory is proven, so attachment alone is not enough for
//!   a mind the person never chose. A chosen mind is handed over on attach, as before.
//! - **What the person is told.** The same sentences ([`Says`]) in the first run and on the
//!   default's row, and once, on the desktop, that it answers from now on.
//!
//! The decision is kept in [`Record::default`] when the desktop starts the Mind's setup, so that
//! the Mind's own `installed` mark, written by that setup, is not read afterwards as "somebody set
//! another mind up" and the machine does not flip to Hermes. `yantrik-update` reads the same
//! record (`hi_mind_chosen`) to keep the Mind running across an update. The record is written whole
//! and renamed over, and one that is missing, empty or cut is not known, which never takes a Mind away.
//!
//! The Mind takes over the conversation only once it was seen to answer ([`settle`]: its model is
//! wired and the gateway would take its call); `installed` alone proves only that it started.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::harness_catalogue::JobView;

/// What the first run and the Hermes row say while it installs.
pub const SETTING_UP: &str = "Setting up Hermes, your mind, about 4 minutes. It needs the internet.";
/// What the first run's model step says before Next: that choosing a model also downloads Hermes, what it is for and how big
/// it is, in words for people who have never heard of a model or a package index (#1989). A download named on the screen that
/// starts it is no secret (Fable, 11 Nov); the README says where it comes from, in its own words.
pub const BEFORE_NEXT: &str = "This also downloads Hermes, the assistant that uses it (about 3 GB).";
/// What the desktop says once, when Hermes takes over, and what the first run says after.
pub const READY: &str = "Hermes is ready; it answers from now on.";
/// The row's reason when the internet was not there to install from.
pub const NO_INTERNET: &str =
    "Hermes was not set up: this computer cannot reach the internet. Press Install again once it can.";
/// The row's reason when no model was picked for it to use.
pub const NO_MODEL: &str =
    "Hermes was not set up: no model is picked for your minds yet. Choose one in Settings → AI accounts, then press Install again.";


/// The five sentences of a default mind, and whether setting it up downloads anything.
#[derive(Debug, PartialEq, Eq)]
pub struct Says {
    /// Before the pick, on the model step: what choosing a model will also set up. Empty when
    /// nothing is downloaded, and then nothing waits for it to be on a screen.
    pub before_next: &'static str,
    pub setting_up: &'static str,
    pub ready: &'static str,
    pub no_internet: &'static str,
    pub no_model: &'static str,
    /// Setting it up fetches something, so it needs the internet.
    pub downloads: bool,
}

pub const HERMES_SAYS: Says =
    Says { before_next: BEFORE_NEXT, setting_up: SETTING_UP, ready: READY, no_internet: NO_INTERNET, no_model: NO_MODEL, downloads: true };

/// Yantrik Mind is on the disc (`mind.sh` fetches nothing), so there is no download to announce and
/// no internet to wait for.
pub const MIND_SAYS: Says = Says {
    before_next: "",
    setting_up: "Setting up Yantrik Mind, your mind. It takes a few seconds.",
    ready: "Yantrik Mind is ready; it answers from now on.",
    no_internet: "",
    no_model: "Yantrik Mind was not set up: no model is picked for your minds yet. Choose one in Settings → AI accounts, then press Install again.",
    downloads: false,
};

/// The sentences of the default mind `id`.
pub fn says(id: &str) -> &'static Says {
    if id == MIND {
        &MIND_SAYS
    } else {
        &HERMES_SAYS
    }
}

/// The first try and one more after a restart. A machine that cannot install Hermes must not
/// spend every boot downloading three gigabytes to fail again.
const MOST_TRIES: u32 = 2;

/// How long a start waits for the internet before saying it is not there. At boot the network
/// often comes up after the shell, and one try used up on that would be a try wasted.
const WAIT_FOR_INTERNET: Duration = Duration::from_secs(90);

pub const MIND: &str = "mind";
pub const HERMES: &str = "hermes";

/// What decides which mind is the default. Each fact is read from a record on this machine, never
/// guessed ([`facts`]); in doubt it is `true`, so that nobody is switched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Facts {
    /// The image carries Yantrik Mind (`/opt/yantrik-mind/bin/yantrik-mind`).
    pub mind_on_image: bool,
    /// The desktop started the Mind's setup as the default ([`Record::default`]).
    pub decided_mind: bool,
    /// The person chose a mind at some time (`preferred_mind` is not empty).
    pub chose_a_mind: bool,
    /// Hermes is, or was, set up or begun here: its `installed` mark, `~/.hermes` (or the copy the
    /// move to the mind account leaves), the marker of that move (which stands when the home shows no
    /// trace), or a try of the desktop's own.
    pub hermes_begun: bool,
    /// Another mind is set up here (Pi's, DeepSeek's or OpenClaw's `installed` mark), which somebody
    /// did by hand or from Settings → Minds. Yantrik Mind's own mark is not one: it is what the
    /// default, or Install on its own row, leaves, and it never makes Hermes the default.
    pub other_mind_set_up: bool,
}

/// The mind that answers for a person who never chose one. The one rule, for every place that asks:
/// Yantrik Mind on a machine that has it, unless the person has chosen, used or begun anything,
/// which keeps what they have. A machine without a finished first run has none of that and gets the
/// Mind, and so does one that said "Not now" at the model step: the facts are the same. An image
/// without the Mind keeps Hermes.
pub fn default_for(facts: &Facts) -> &'static str {
    if !facts.mind_on_image {
        HERMES
    } else if facts.decided_mind {
        MIND
    } else if facts.chose_a_mind || facts.hermes_begun || facts.other_mind_set_up {
        HERMES
    } else {
        MIND
    }
}

/// The facts on this machine, for the person whose home is `home`.
pub fn facts(home: &Path, mind_on_image: bool, chosen: &str, hermes_moved: bool) -> Facts {
    let record = load_record(&record_path(home));
    let decided_mind = record.default == MIND;
    let state = home.join(".local/state/yantrik/harnesses");
    Facts {
        mind_on_image,
        decided_mind,
        chose_a_mind: !chosen.is_empty(),
        // A try of the desktop's own before it kept a decision was Hermes's.
        hermes_begun: proven_marker(home, HERMES).exists()
            || home.join(".hermes").exists()
            || home.join(".hermes.yantrik-moved").exists()
            || hermes_moved
            || (record.tries > 0 && !decided_mind),
        other_mind_set_up: ["pi", "deepseek", "openclaw"].iter().any(|id| state.join(id).join("installed").exists()),
    }
}

/// The default mind of the person whose home is `home`.
pub fn which_in(home: &Path, mind_on_image: bool) -> &'static str {
    default_for(&facts(home, mind_on_image, &crate::wire::settings::chosen_mind(), crate::provider_handoff::hermes_moved()))
}

/// The default mind of this machine.
pub fn which() -> &'static str {
    which_in(&home(), Path::new(crate::harness_catalogue::MIND_PROGRAM).exists())
}

/// What this machine remembers about setting the default mind up.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Record {
    /// Installs started by the desktop itself, never by a button: Hermes's. For the Mind it stands at
    /// [`MOST_TRIES`] whatever was tried ([`Record::count`]), so that an older shell, which reads only
    /// this field, finds nothing left to start after a rollback.
    pub tries: u32,
    /// The Mind's own tries, in a field an older shell does not read.
    pub mind_tries: u32,
    /// The Mind is wired to the person's model and the gateway would take its call
    /// ([`crate::default_mind_settle::decide`]): only then does it take over the conversation, and `yantrik-update`
    /// keeps a default Mind running only then.
    pub answered: bool,
    /// "It is ready" has been said.
    pub announced: bool,
    /// The default mind the desktop started setting up (`mind`), kept so that the Mind's own marks,
    /// written by that setup, do not change who the default is. Empty: nothing was started, or
    /// Hermes was, before this field existed.
    pub default: String,
}

impl Record {
    /// The tries made at the default `which`.
    pub fn tries_of(&self, which: &str) -> u32 {
        if which == MIND {
            self.mind_tries
        } else {
            self.tries
        }
    }

    /// One more try at `which`, and the decision kept with it for the Mind: its own marks, written by
    /// the setup that follows, must not read as another mind set up by somebody.
    fn count(&mut self, which: &str) {
        if which == MIND {
            self.mind_tries += 1;
            self.default = MIND.to_string();
            // What an older shell reads: no try left, so a rollback starts nothing, least of all
            // three gigabytes of Hermes.
            self.tries = self.tries.max(MOST_TRIES);
        } else {
            self.tries += 1;
        }
    }
}

/// Why the first run asked, which decides what may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// The model step is done: start, unless an install was ever started here.
    FirstRun,
    /// The shell started: carry on an install the first run started and that never finished.
    Restart,
}

/// What a start did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Started,
    /// Installed and proven already; nothing to do.
    Proven,
    /// The desktop is locked: nothing was tried or counted, and it is asked again.
    Locked,
    /// The first run has not yet put [`BEFORE_NEXT`] on a screen: nothing was tried or counted.
    NotShown,
    /// Started before (the first run), or tried as often as it may be (a restart).
    NotAgain,
    /// An install of it is running now.
    Running,
    NoModel,
    Offline,
    Failed(String),
}

/// The facts a start depends on and the two things it does, apart from the machine so the rules
/// can be tested without a network or a three-gigabyte download.
pub trait Machine {
    /// The default mind here ([`default_for`] on this machine's facts).
    fn which(&self) -> &'static str;
    /// The gateway has a model picked for every mind.
    fn picked(&self) -> bool;
    /// The installer wrote `installed`: it answers, remembers and reaches the desktop.
    fn proven(&self) -> bool;
    /// An install of it is running: a job on this shell's board, or an installer an earlier shell
    /// started that is still going.
    fn installing(&self) -> bool;
    fn online(&self) -> bool;
    /// The desktop is locked (the Mind attaches to an unlocked one).
    fn locked(&self) -> bool;
    /// The default's `before_next` sentence has been put on the first run's screen in this shell.
    fn sentence_shown(&self) -> bool;
    fn install(&self) -> Result<(), String>;
    /// Say on the row why it was not installed.
    fn refuse(&self, why: &str);
    fn record(&self) -> Record;
    fn keep(&self, record: &Record);
}

/// Start the install when the rules say so. At most one start per call, and none after
/// [`MOST_TRIES`] across the life of the machine.
pub fn begin(machine: &dyn Machine, when: When) -> Outcome {
    let which = machine.which();
    let says = says(which);
    if machine.proven() {
        return Outcome::Proven;
    }
    let mut record = machine.record();
    let tries = record.tries_of(which);
    let may = match when {
        When::FirstRun => tries == 0,
        When::Restart => tries > 0 && tries < MOST_TRIES,
    };
    if !may {
        // A Mind that was never tried and has no model to use: the row says so, whatever the reason
        // the first run ended without one ("Not now"). Said again at every start, nothing is counted.
        if which == MIND && tries == 0 && !machine.picked() && !machine.installing() {
            machine.refuse(says.no_model);
            return Outcome::NoModel;
        }
        return Outcome::NotAgain;
    }
    // A locked desktop cannot attach the Mind, and a setup that fails on that has used the last try:
    // nothing is started, or counted, until it is unlocked.
    if which == MIND && machine.locked() {
        return Outcome::Locked;
    }
    // A download the person was not told about is not started: the first run's start waits for the
    // sentence (a restart carries on one that was started after it).
    if when == When::FirstRun && !says.before_next.is_empty() && !machine.sentence_shown() {
        return Outcome::NotShown;
    }
    if machine.installing() {
        return Outcome::Running;
    }
    if !machine.picked() {
        // Not counted: nothing was tried, and nothing tries again by itself either.
        machine.refuse(says.no_model);
        return Outcome::NoModel;
    }
    // Counted before anything runs, so a shell that dies in the next second does not get a
    // fresh try out of it at the next boot.
    record.count(which);
    machine.keep(&record);
    if says.downloads && !machine.online() {
        machine.refuse(says.no_internet);
        return Outcome::Offline;
    }
    match machine.install() {
        Ok(()) => Outcome::Started,
        Err(why) => {
            machine.refuse(&why);
            Outcome::Failed(why)
        }
    }
}

/// What the first run says about the default mind `which`: before it was started, what choosing a model
/// will download ([`Says::before_next`], nothing for the Mind); then the row's own words.
pub fn words(which: &str, record: &Record, proven: bool, job: Option<&JobView>) -> String {
    let says = says(which);
    let tried = record.tries_of(which) > 0;
    if proven {
        return if tried { says.ready.to_string() } else { String::new() };
    }
    match job {
        Some(job) if job.running => says.setting_up.to_string(),
        Some(job) if !job.error.is_empty() => reason(job),
        _ if tried => says.setting_up.to_string(),
        _ => says.before_next.to_string(),
    }
}

/// Why a setup failed, in the installer's own last line ("Yantrik Mind would not start …") and not
/// in "install failed: it exited 1", which says nothing a person can act on. A job that printed
/// nothing keeps its error.
fn reason(job: &JobView) -> String {
    job.log.lines().map(str::trim).rfind(|l| !l.is_empty()).map_or_else(|| job.error.clone(), str::to_string)
}

/// The decision to keep when Install is pressed on `id`'s row: the Mind's, while it is the default
/// and was not yet kept (`which` is the rule's answer before anything is written). Its own `installed`
/// mark, written by that install, would otherwise be one more thing set up here.
fn decision_to_keep(record: &Record, which: &str, id: &str) -> Option<Record> {
    (id == MIND && which == MIND && record.default != MIND).then(|| Record { default: MIND.to_string(), ..record.clone() })
}

// ── This machine ────────────────────────────────────────────────────────────────────────────

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"))
}

/// `~/.local/state/yantrik/harnesses/<id>/installed`, which the installer writes only once all
/// three proofs pass (harnesses/lib/install/common.sh, `harness_state`).
pub fn proven_marker(home: &Path, id: &str) -> PathBuf {
    home.join(".local/state/yantrik/harnesses").join(id).join("installed")
}

/// Whether the default mind may answer: installed and proven on this machine, and for the Mind
/// also wired and seen to be taken by the gateway (`Record::answered`). `installed` alone is no proof
/// of that: its proof of an answer is "its own" until the model is wired, after `installed` is written.
pub fn proven() -> bool {
    let home = home();
    answers(&home, which(), &load_record(&record_path(&home)))
}

fn answers(home: &Path, which: &str, record: &Record) -> bool {
    proven_marker(home, which).exists() && (which != MIND || record.answered)
}

fn record_path(home: &Path) -> PathBuf {
    home.join(".local/state/yantrik/default-mind.json")
}

/// What the record says, or `None` when it is missing, empty or cut: not known, which is never a
/// reason to take a Mind away that is set up (the facts do not read it as one).
pub fn read_record(path: &Path) -> Option<Record> {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok())
}

pub fn load_record(path: &Path) -> Record {
    read_record(path).unwrap_or_default()
}

/// Written beside the record, flushed, and renamed over it: a crash leaves the old record or the new
/// one, never half of either.
fn keep_record(path: &Path, record: &Record) {
    use std::io::Write as _;
    let text = match serde_json::to_string(record) {
        Ok(text) => text + "\n",
        Err(e) => return tracing::warn!(error = %e, "could not write what was done about the default mind"),
    };
    let written = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("json.tmp");
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if let Err(e) = written {
        tracing::warn!(error = %e, "could not keep what was done about the default mind");
    }
}

/// An installer for `id` running under `proc`, whoever started it. A shell that crashed leaves
/// its job's `sh` behind, still installing, and a second one beside it would be two processes
/// writing one `~/.hermes`.
pub fn installer_running(proc: &Path, id: &str) -> bool {
    let needle = format!("lib/install/{id}.sh");
    let Ok(entries) = std::fs::read_dir(proc) else { return false };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        std::fs::read(entry.path().join("cmdline"))
            .map(|raw| String::from_utf8_lossy(&raw).replace('\0', " ").contains(&needle))
            .unwrap_or(false)
    })
}

/// Whether the place Hermes installs from answers, waiting up to `within` for it.
fn reachable(within: Duration) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let deadline = Instant::now() + within;
    loop {
        let reached = ("github.com", 443)
            .to_socket_addrs()
            .ok()
            .and_then(|mut addrs| addrs.next())
            .is_some_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(5)).is_ok());
        if reached || Instant::now() >= deadline {
            return reached;
        }
        std::thread::sleep(Duration::from_secs(10));
    }
}

struct Here {
    home: PathBuf,
}

impl Machine for Here {
    fn which(&self) -> &'static str {
        which_in(&self.home, Path::new(crate::harness_catalogue::MIND_PROGRAM).exists())
    }
    fn picked(&self) -> bool {
        !crate::picker::choices::load(&crate::picker::choices::path()).model.is_empty()
    }
    fn proven(&self) -> bool {
        proven_marker(&self.home, self.which()).exists()
    }
    fn installing(&self) -> bool {
        let id = self.which();
        crate::harness_install::running(id) || installer_running(Path::new("/proc"), id)
    }
    fn online(&self) -> bool {
        reachable(WAIT_FOR_INTERNET)
    }
    fn locked(&self) -> bool {
        crate::session_lock::is_locked()
    }
    fn sentence_shown(&self) -> bool {
        SENTENCE_SHOWN.load(Ordering::SeqCst)
    }
    fn install(&self) -> Result<(), String> {
        let id = self.which();
        crate::wire::harness::install(id).map(|command| {
            tracing::info!(harness = id, command = %command, "setting up the default mind");
        })
    }
    fn refuse(&self, why: &str) {
        crate::harness_install::refuse(self.which(), why);
    }
    fn record(&self) -> Record {
        load_record(&record_path(&self.home))
    }
    fn keep(&self, record: &Record) {
        keep_record(&record_path(&self.home), record);
    }
}

/// One start at a time in this shell: the first run's pick and its Try again can both arrive
/// while the first is still waiting for the internet.
static STARTING: Mutex<()> = Mutex::new(());

/// Set once the first run's words for the default mind have been put on its screen, whose steps all
/// draw them: the model step before the pick, and the welcome step when the installer carried the pick.
static SENTENCE_SHOWN: AtomicBool = AtomicBool::new(false);

/// How often a start that is waiting for the sentence looks again.
const WAIT_FOR_SENTENCE: Duration = Duration::from_millis(500);

/// The first run's screen now carries `words` (what [`words_now`] said): note that the person has been
/// shown [`BEFORE_NEXT`], which lets a waiting start go ahead.
pub fn published(words: &str) {
    if words == BEFORE_NEXT {
        SENTENCE_SHOWN.store(true, Ordering::SeqCst);
    }
}

/// Install was pressed on `id`'s row: if that is the Mind and it is the default, keep that first, as
/// [`begin`] does, so that its own `installed` mark is not read afterwards as a different story.
pub fn keep_decision(id: &str) {
    let home = home();
    let path = record_path(&home);
    let record = load_record(&path);
    if let Some(record) = decision_to_keep(&record, which(), id) {
        keep_record(&path, &record);
    }
}

/// How long the Mind's wiring is tried, and how often: the front may attach before the engine has
/// opened the memory socket the provider is posted to.
const WIRING_FOR: Duration = Duration::from_secs(30);
const WIRING_EVERY: Duration = Duration::from_secs(3);

/// The Mind's model step, tried again for [`WIRING_FOR`] when it fails: [`crate::wire::harness_provider::wire_installed`]
/// at an install, where the engine may not have opened its socket yet.
pub fn wire_with_retry() -> Result<crate::provider_handoff::Wired, String> {
    crate::default_mind_settle::keep_trying(WIRING_FOR, WIRING_EVERY, || crate::wire::harness_provider::wire_installed(MIND), std::thread::sleep)
}

/// At a start of the shell: a default Mind the desktop set up that is not on the person's model yet
/// (the engine was not up at its install, or the shell ended before) is given it, as at an install.
/// Only one that has no provider (`needs_model`) is written to, and one the person gave its own models
/// or a provider of their own is left alone; an attached Mind that has a provider is not "not ready",
/// it is done. Quiet when there is nothing to do; the next start tries again.
fn wire_again(home: &Path) {
    let record = load_record(&record_path(home));
    if record.default != MIND
        || !proven_marker(home, MIND).exists()
        || crate::provider_handoff::uses_gateway(home, MIND)
        || crate::provider_handoff::uses_own_models(home, MIND)
    {
        return;
    }
    let tried = crate::default_mind_settle::keep_trying(
        WIRING_FOR,
        WIRING_EVERY,
        || match crate::wire::harness_provider::wire_installed(MIND) {
            Ok(crate::provider_handoff::Wired::AsksFirst) => Err("the Mind has not said that it needs a model".to_string()),
            Ok(wired) => Ok(wired),
            Err(e) => Err(e),
        },
        std::thread::sleep,
    );
    match tried {
        Ok(wired) => tracing::info!(?wired, "the default mind was given the person's model at the start"),
        Err(e) => tracing::info!(error = %e, "the default mind was not given a model at the start; the next start tries again"),
    }
}

/// One look at a time: it reads the record and writes it back.
static SETTLING: Mutex<()> = Mutex::new(());

/// Look at whether the default Mind can answer, say on its row why not, and let it take over when it
/// can ([`crate::default_mind_settle::decide`]; this reads what the machine says and writes what it
/// decided). Asked when the shell starts, when the accounts have been read, after the sharing step of
/// the first run, after a change of sharing or of the picked model, and after the Mind's setup. It
/// can wait on files and the gateway's routing, so never on the UI thread: [`settle_soon`].
pub fn settle() {
    use crate::default_mind_settle::{decide, File, Route, Say, Seen};
    let _one = SETTLING.lock().unwrap_or_else(|e| e.into_inner());
    let home = home();
    let path = record_path(&home);
    let file = match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::Missing,
        _ => match read_record(&path) {
            Some(_) => File::Read,
            None => File::Unreadable,
        },
    };
    let mut record = load_record(&path);
    let routed = crate::gateway::route_for(MIND, yantrik_gateway::PICKED);
    let route = match &routed {
        // The shell starts locked and the accounts are read after the unlock: until then a refusal
        // says nothing of the model. Private mode pauses every call, whichever model it is.
        _ if !crate::ai_accounts::read() => Route::NotKnown,
        Err(r) if r.code == "private_mode" => Route::NotKnown,
        Err(r) => Route::Refused { code: r.code.to_string(), message: r.message.clone() },
        Ok(_) => Route::Takes,
    };
    let takes_tools = routed.as_ref().ok().and_then(|r| crate::ai_accounts::catalogue().find(&r.asked).map(|m| m.caps.tools));
    let seen = Seen {
        default_is_mind: which() == MIND,
        installed: proven_marker(&home, MIND).exists(),
        file,
        decided_mind: record.default == MIND,
        answered: record.answered,
        picked: !crate::picker::choices::load(&crate::picker::choices::path()).model.is_empty(),
        wired: crate::provider_handoff::uses_gateway(&home, MIND),
        route,
        takes_tools,
    };
    let verdict = decide(&seen);
    match &verdict.say {
        Say::Keep => {}
        Say::Nothing => crate::harness_install::unsay(MIND),
        Say::Why(why) => crate::harness_install::say(MIND, why),
    }
    if record.answered != verdict.answered {
        record.answered = verdict.answered;
        keep_record(&path, &record);
        tracing::info!(answered = verdict.answered, "the default mind");
    }
}

/// [`settle`], on a thread of its own.
pub fn settle_soon() {
    if let Err(e) = std::thread::Builder::new().name("settle-mind".into()).spawn(settle) {
        tracing::warn!(error = %e, "no thread to look at the default mind");
    }
}

/// Start the default mind's install in the background if the rules say so, once the first run has
/// shown [`BEFORE_NEXT`] (a first start waits for it, however long that takes). Never on the live
/// image: the person has not installed yet, and what it would download is lost at reboot.
pub fn start(when: When) {
    if crate::lock::live_session() {
        return;
    }
    let spawned = std::thread::Builder::new().name("default-mind".into()).spawn(move || {
        let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
        let here = Here { home: home() };
        let mut outcome = begin(&here, when);
        while matches!(outcome, Outcome::NotShown | Outcome::Locked) {
            std::thread::sleep(WAIT_FOR_SENTENCE);
            outcome = begin(&here, when);
        }
        tracing::info!(harness = here.which(), ?when, ?outcome, "default mind");
        // A Mind that is set up but not yet on the person's model gets it; then it is looked at, and
        // its row says why not until it can answer (later changes ask again: `settle`).
        if which() == MIND {
            wire_again(&home());
        }
        settle();
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "no thread to set up the default mind");
    }
}

/// The first run's line about the default mind.
pub fn words_now() -> String {
    let home = home();
    let which = which_in(&home, Path::new(crate::harness_catalogue::MIND_PROGRAM).exists());
    let job = crate::harness_install::views().remove(which);
    let record = load_record(&record_path(&home));
    words(which, &record, answers(&home, which, &record), job.as_ref())
}

/// The desktop has just handed the conversation to the default mind, which nobody chose: say so,
/// once for the life of the machine, not at every boot.
pub fn handed_over() {
    let path = record_path(&home());
    let mut record = load_record(&path);
    if record.announced {
        return;
    }
    record.announced = true;
    keep_record(&path, &record);
    use yantrik_app_runtime::notify::{Level, Notification};
    yantrik_app_runtime::notify::send(Notification::new("Yantrik", says(which()).ready).urgency(Level::Normal));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// #2039 point 3, the limit that matters most: from the facts of a machine to what the Mind does,
    /// for everybody who uses or chose something. An update starts nothing and switches nobody.
    #[test]
    fn nobody_who_chose_or_uses_something_is_handed_to_the_mind() {
        use crate::default_mind_settle::{decide, File, Route, Say, Seen};
        let seen_for = |facts: &Facts, file: File, decided_mind: bool| Seen {
            default_is_mind: default_for(facts) == MIND,
            installed: true,
            file,
            decided_mind,
            answered: false,
            picked: true,
            wired: true,
            route: Route::Takes,
            takes_tools: Some(true),
        };
        let image = Facts { mind_on_image: true, ..Default::default() };
        // Chosen by hand, one at a time: Hermes, Pi, DeepSeek, OpenClaw, the Companion (any choice).
        let by_hand = [
            Facts { chose_a_mind: true, ..image },
            Facts { chose_a_mind: true, hermes_begun: true, ..image },
            Facts { other_mind_set_up: true, ..image },
            Facts { hermes_begun: true, ..image },
        ];
        for facts in &by_hand {
            for file in [File::Missing, File::Read, File::Unreadable] {
                let verdict = decide(&seen_for(facts, file, false));
                assert!(!verdict.answered && verdict.say == Say::Nothing, "{facts:?} {file:?}: {verdict:?}");
            }
        }
        // The Mind installed once and never chosen, no record: the rule says Mind, the record does not.
        let nothing_else = seen_for(&image, File::Missing, false);
        assert!(nothing_else.default_is_mind);
        assert!(!decide(&nothing_else).answered, "it was installed by hand and nobody asked for it to answer");
        // What the desktop started, on the other hand, takes over once it can.
        assert!(decide(&seen_for(&image, File::Read, true)).answered);
    }

    #[derive(Default)]
    struct Fake {
        /// The default here is Yantrik Mind.
        mind: bool,
        picked: bool,
        proven: bool,
        installing: Cell<bool>,
        offline: bool,
        locked: bool,
        /// The first run has not drawn `BEFORE_NEXT` yet.
        unshown: Cell<bool>,
        fails: bool,
        installs: Cell<u32>,
        refused: RefCell<Vec<String>>,
        record: RefCell<Record>,
    }

    impl Machine for Fake {
        fn which(&self) -> &'static str {
            if self.mind {
                MIND
            } else {
                HERMES
            }
        }
        fn picked(&self) -> bool {
            self.picked
        }
        fn proven(&self) -> bool {
            self.proven
        }
        fn installing(&self) -> bool {
            self.installing.get()
        }
        fn online(&self) -> bool {
            !self.offline
        }
        fn locked(&self) -> bool {
            self.locked
        }
        fn sentence_shown(&self) -> bool {
            !self.unshown.get()
        }
        fn install(&self) -> Result<(), String> {
            if self.fails {
                return Err("nothing on this machine describes a harness called `hermes`".into());
            }
            self.installs.set(self.installs.get() + 1);
            // The job is on the board from here on.
            self.installing.set(true);
            Ok(())
        }
        fn refuse(&self, why: &str) {
            self.refused.borrow_mut().push(why.to_string());
        }
        fn record(&self) -> Record {
            self.record.borrow().clone()
        }
        fn keep(&self, record: &Record) {
            *self.record.borrow_mut() = record.clone();
        }
    }

    fn picked() -> Fake {
        Fake { picked: true, ..Default::default() }
    }

    #[test]
    fn the_first_run_starts_exactly_one_hermes_install_once_a_model_is_picked() {
        let m = picked();
        assert_eq!(begin(&m, When::FirstRun), Outcome::Started);
        // The pick again, Try again, going back and choosing another model: still one.
        assert_eq!(begin(&m, When::FirstRun), Outcome::NotAgain);
        m.installing.set(false);
        assert_eq!(begin(&m, When::FirstRun), Outcome::NotAgain);
        assert_eq!(m.installs.get(), 1);
        assert_eq!(m.record().tries, 1);
    }

    #[test]
    fn nothing_is_downloaded_before_the_sentence_that_names_it_is_on_screen() {
        let m = Fake { picked: true, unshown: Cell::new(true), ..Default::default() };
        for when in [When::FirstRun, When::FirstRun] {
            assert_eq!(begin(&m, when), Outcome::NotShown);
        }
        assert_eq!((m.installs.get(), m.record().tries), (0, 0), "nothing started, and nothing was used up");
        // The first run puts the words on screen (the model step, or the welcome step when the
        // installer carried the pick): only then does the pick start it.
        published(&words(HERMES, &Record::default(), false, None));
        assert!(SENTENCE_SHOWN.load(Ordering::SeqCst));
        m.unshown.set(false);
        assert_eq!(begin(&m, When::FirstRun), Outcome::Started);
        assert_eq!(m.installs.get(), 1);
    }

    #[test]
    fn what_is_shown_before_the_pick_is_the_sentence_and_what_it_says_after_is_the_install() {
        let before = words(HERMES, &Record::default(), false, None);
        assert_eq!(before, BEFORE_NEXT);
        assert!(before.contains("3 GB") && before.contains("Hermes") && !before.contains("GitHub"), "in words for people, with its size");
        let after = words(HERMES, &Record { tries: 1, ..Default::default() }, false, None);
        assert_eq!(after, SETTING_UP);
        published(&after);
        // Not a sentence the person was shown before: it does not count as that.
        let seen = SENTENCE_SHOWN.load(Ordering::SeqCst);
        published("something else");
        assert_eq!(SENTENCE_SHOWN.load(Ordering::SeqCst), seen);
    }

    #[test]
    fn no_install_starts_without_a_model_and_the_row_says_why() {
        let m = Fake::default();
        assert_eq!(begin(&m, When::FirstRun), Outcome::NoModel);
        assert_eq!(m.installs.get(), 0);
        assert_eq!(*m.refused.borrow(), [NO_MODEL]);
        assert_eq!(m.record().tries, 0, "nothing was tried, so nothing is used up");
    }

    #[test]
    fn no_internet_is_said_on_the_row_and_tried_once_more_after_a_restart_and_never_again() {
        let m = Fake { picked: true, offline: true, ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::Offline);
        assert_eq!(*m.refused.borrow(), [NO_INTERNET]);
        assert_eq!(begin(&m, When::Restart), Outcome::Offline);
        for _ in 0..5 {
            assert_eq!(begin(&m, When::Restart), Outcome::NotAgain, "no loop: two tries in all");
        }
        assert_eq!(m.record().tries, MOST_TRIES);
        assert_eq!(m.installs.get(), 0);
    }

    #[test]
    fn a_reboot_mid_install_starts_it_once_more_and_a_proven_one_is_left_alone() {
        let m = picked();
        begin(&m, When::FirstRun);
        // The reboot: the board is empty and nothing is installing.
        m.installing.set(false);
        assert_eq!(begin(&m, When::Restart), Outcome::Started);
        m.installing.set(false);
        assert_eq!(begin(&m, When::Restart), Outcome::NotAgain);
        assert_eq!(m.installs.get(), 2);

        let done = Fake { picked: true, proven: true, ..Default::default() };
        assert_eq!(begin(&done, When::FirstRun), Outcome::Proven);
        assert_eq!(begin(&done, When::Restart), Outcome::Proven);
        assert_eq!(done.installs.get(), 0);
    }

    #[test]
    fn a_restart_never_starts_an_install_the_first_run_did_not() {
        // A machine set up before the default existed, or one whose first run had no model:
        // a restart installs nothing it was not asked to.
        let m = picked();
        assert_eq!(begin(&m, When::Restart), Outcome::NotAgain);
        assert_eq!(m.installs.get(), 0);
    }

    #[test]
    fn two_installs_never_run_at_once() {
        let m = picked();
        m.installing.set(true);
        assert_eq!(begin(&m, When::FirstRun), Outcome::Running);
        assert_eq!(m.installs.get(), 0);
        assert_eq!(m.record().tries, 0, "the one running is not this desktop's try to count");
    }

    #[test]
    fn an_install_that_cannot_start_says_why_on_the_row() {
        let m = Fake { picked: true, fails: true, ..Default::default() };
        assert!(matches!(begin(&m, When::FirstRun), Outcome::Failed(_)));
        assert_eq!(m.refused.borrow().len(), 1);
    }

    #[test]
    fn the_first_run_says_setting_up_then_ready_or_the_rows_reason() {
        let fresh = Record::default();
        let started = Record { tries: 1, ..Default::default() };
        let running = JobView { running: true, ..Default::default() };
        let failed = JobView { error: "install failed: it exited 1".into(), ..Default::default() };
        assert_eq!(words(HERMES, &fresh, false, None), BEFORE_NEXT, "before it starts, the screen says what choosing a model sets up");
        assert_eq!(words(HERMES, &started, false, Some(&running)), SETTING_UP);
        assert_eq!(words(HERMES, &started, false, None), SETTING_UP, "after a reboot, before the job is back");
        assert_eq!(words(HERMES, &started, false, Some(&failed)), "install failed: it exited 1");
        assert_eq!(words(HERMES, &started, true, None), READY);
        assert_eq!(words(HERMES, &fresh, true, None), "", "a Hermes the first run did not set up is not news here");
    }

    #[test]
    fn the_sentences_are_the_ones_the_owner_asked_for() {
        assert_eq!(SETTING_UP, "Setting up Hermes, your mind, about 4 minutes. It needs the internet.");
        assert_eq!(READY, "Hermes is ready; it answers from now on.");
    }

    /// Round 5, high 2: the model step names the download before Next, and the README names the same
    /// one (and, #1989, says where it comes from), so the screen, the row and the README cannot drift apart.
    #[test]
    fn the_model_step_names_the_hermes_download_the_readme_names() {
        assert_eq!(BEFORE_NEXT, "This also downloads Hermes, the assistant that uses it (about 3 GB).");
        // The screen says it for people; the README says where it comes from, and the size is the same in both.
        let readme = include_str!("../../../README.md").split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(readme.contains("about 3 GB from GitHub and Python's package index"), "the README does not say what Hermes downloads");
        assert!(BEFORE_NEXT.contains("about 3 GB"));
        // The same mind, named the same way, in the sentence before the install and while it runs.
        assert!(BEFORE_NEXT.contains("Hermes") && SETTING_UP.contains("Hermes") && HERMES == "hermes");
    }

    #[test]
    fn the_proof_is_the_file_the_installer_writes_after_all_three_proofs() {
        let home = Path::new("/home/p");
        assert_eq!(proven_marker(home, "hermes"), Path::new("/home/p/.local/state/yantrik/harnesses/hermes/installed"));
    }

    #[test]
    fn an_installer_left_running_by_an_earlier_shell_is_found() {
        let proc = std::env::temp_dir().join(format!("default-mind-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&proc);
        std::fs::create_dir_all(proc.join("self")).unwrap();
        std::fs::create_dir_all(proc.join("41")).unwrap();
        std::fs::write(proc.join("41/cmdline"), b"sh\0-lc\0sh /opt/yantrik/share/harnesses/pi/../lib/install/pi.sh\0").unwrap();
        assert!(!installer_running(&proc, "hermes"));
        std::fs::create_dir_all(proc.join("42")).unwrap();
        std::fs::write(proc.join("42/cmdline"), b"sh\0/opt/yantrik/share/harnesses/hermes/../lib/install/hermes.sh\0/x\0").unwrap();
        assert!(installer_running(&proc, "hermes"));
        let _ = std::fs::remove_dir_all(&proc);
    }

    /// The nightly may be built without Yantrik Mind (`YANTRIK_ISO_WITHOUT_MIND=1`). What is drawn
    /// before any mind has attached, or whatever is attached, must not name it.
    #[test]
    fn with_no_mind_installed_the_dock_the_home_box_and_private_mode_name_no_yantrik_mind() {
        let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../yantrik-ui-slint/ui");
        let read = |f: &str| std::fs::read_to_string(ui.join(f)).unwrap();
        let mind = ["Yantrik", " Mind"].concat();
        let live = |src: &str| -> Vec<String> {
            src.lines()
                .map(|l| l.split("//").next().unwrap_or(""))
                .filter(|l| l.contains(&mind))
                .map(str::to_string)
                .collect()
        };
        for f in ["components/grounded_dock.slint", "components/desktop_home.slint", "components/mind_mode_menu.slint", "onboarding_first_run.slint"] {
            assert_eq!(live(&read(f)), Vec::<String>::new(), "{f} names a mind that may not be here");
        }
        let menu = read("components/mind_mode_menu.slint");
        assert!(menu.contains("\"Turn every mind off and record nothing, until you end it.\""), "\"the Mind\" read as Yantrik Mind");
        assert!(!menu.contains("\"The Mind is off") && !menu.contains("\"Turn the Mind off"));
        assert!(read("app.slint").contains("mind-label: root.assistant-display-name;"), "the dock says the assistant's one name");
        assert!(!read("components/desktop_home.slint").contains("your mind") && !read("components/grounded_dock.slint").contains("Your mind"), "no \"your mind\" fallback: it is Yantrik");
    }

    #[test]
    fn the_record_survives_a_restart_and_a_missing_one_is_a_machine_never_tried() {
        let dir = std::env::temp_dir().join(format!("default-mind-record-{}", std::process::id()));
        let path = record_path(&dir);
        assert_eq!(load_record(&path), Record::default());
        let kept = Record { tries: MOST_TRIES, mind_tries: 1, announced: true, default: MIND.into(), answered: true };
        keep_record(&path, &kept);
        assert_eq!(load_record(&path), kept);
        // A record from before the decision was kept reads as Hermes's: the field is empty.
        std::fs::write(&path, "{\"tries\":1,\"announced\":true}\n").unwrap();
        assert_eq!(load_record(&path), Record { tries: 1, announced: true, ..Default::default() });
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── Who gets which default (#2039) ──────────────────────────────────────────────────────

    const NEW_MACHINE: Facts =
        Facts { mind_on_image: true, decided_mind: false, chose_a_mind: false, hermes_begun: false, other_mind_set_up: false };

    /// The one rule, as a table: a new machine gets the Mind, and nobody who has chosen, used or begun
    /// something else is moved off it. Every other test of the default goes through [`facts`] to this.
    #[test]
    fn who_gets_which_default() {
        let table: [(&str, Facts, &str); 11] = [
            ("a new machine", NEW_MACHINE, MIND),
            ("a machine that has not finished its first run: no fact differs", NEW_MACHINE, MIND),
            ("\"Not now\" at the model step: no fact differs, the row says no model is picked", NEW_MACHINE, MIND),
            ("a new machine whose image carries no Mind", Facts { mind_on_image: false, ..NEW_MACHINE }, HERMES),
            ("Hermes set up, by the desktop or by hand", Facts { hermes_begun: true, ..NEW_MACHINE }, HERMES),
            ("Hermes half set up (a try, `~/.hermes`, no `installed`)", Facts { hermes_begun: true, ..NEW_MACHINE }, HERMES),
            ("another mind chosen", Facts { chose_a_mind: true, ..NEW_MACHINE }, HERMES),
            ("the Mind itself chosen before it was the default", Facts { chose_a_mind: true, ..NEW_MACHINE }, HERMES),
            ("another mind set up and never chosen", Facts { other_mind_set_up: true, ..NEW_MACHINE }, HERMES),
            ("the Mind the desktop set up as the default, whose own `installed` mark now says it is set up", Facts { decided_mind: true, other_mind_set_up: true, ..NEW_MACHINE }, MIND),
            ("the image lost the Mind after the desktop set it up", Facts { decided_mind: true, mind_on_image: false, ..NEW_MACHINE }, HERMES),
        ];
        for (who, facts, want) in table {
            assert_eq!(default_for(&facts), want, "{who}");
        }
    }

    fn a_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("default-mind-home-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x\n").unwrap();
    }

    /// The records the facts are read from: what each one makes true, and that a bare home makes none.
    #[test]
    fn the_facts_come_from_the_records_there_are() {
        let home = a_home("facts");
        assert_eq!(facts(&home, true, "", false), NEW_MACHINE);
        assert_eq!(which_in_facts(&home, true, ""), MIND);
        assert!(!facts(&home, false, "", false).mind_on_image);
        assert!(facts(&home, true, "pi", false).chose_a_mind, "any chosen mind, the built-in included");

        touch(proven_marker(&home, HERMES));
        assert!(facts(&home, true, "", false).hermes_begun, "the installer's mark");
        let _ = std::fs::remove_dir_all(&home);

        for what in [".hermes/config.yaml", ".hermes.yantrik-moved/x"] {
            let home = a_home("hermes-files");
            touch(home.join(what));
            assert!(facts(&home, true, "", false).hermes_begun, "{what}");
            let _ = std::fs::remove_dir_all(&home);
        }

        let home = a_home("tries");
        keep_record(&record_path(&home), &Record { tries: 1, ..Default::default() });
        assert!(facts(&home, true, "", false).hermes_begun, "a try of the desktop's own, from before the decision was kept, was Hermes's");
        assert_eq!(which_in_facts(&home, true, ""), HERMES);
        keep_record(&record_path(&home), &Record { tries: MOST_TRIES, mind_tries: 1, default: MIND.into(), ..Default::default() });
        touch(proven_marker(&home, MIND));
        let f = facts(&home, true, "", false);
        assert!(f.decided_mind && !f.hermes_begun && !f.other_mind_set_up);
        assert_eq!(default_for(&f), MIND, "the Mind's own mark, written by the setup the default started, changes nothing");
        let _ = std::fs::remove_dir_all(&home);

        for id in ["pi", "deepseek", "openclaw"] {
            let home = a_home(id);
            touch(proven_marker(&home, id));
            assert!(facts(&home, true, "", false).other_mind_set_up, "{id}");
            assert_eq!(which_in_facts(&home, true, ""), HERMES, "{id}: set up by somebody, so nobody is moved");
            let _ = std::fs::remove_dir_all(&home);
        }

        // The Mind's own mark is never a reason for Hermes, whoever wrote it (the default, Install on
        // its row, or a hand): #2039 point 2.
        let home = a_home("mind-mark");
        touch(proven_marker(&home, MIND));
        assert_eq!(which_in_facts(&home, true, ""), MIND);
        let _ = std::fs::remove_dir_all(&home);

        // The marker of Hermes's move to the mind account stands when the home shows no trace.
        let home = a_home("moved");
        assert_eq!(default_for(&facts(&home, true, "", true)), HERMES);
        assert!(facts(&home, true, "", true).hermes_begun);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// #2039 point 4: a record that is missing, empty or cut is not known, and never takes the Mind
    /// away from a machine where it is installed.
    #[test]
    fn a_damaged_record_never_takes_an_installed_mind_away() {
        for (what, text) in [("missing", None), ("empty", Some("")), ("cut", Some("{\"tries\":2,\"mind_tries\":1,\"defa")), ("not json", Some("\0\0\0"))] {
            let home = a_home(what);
            touch(proven_marker(&home, MIND));
            if let Some(text) = text {
                std::fs::create_dir_all(record_path(&home).parent().unwrap()).unwrap();
                std::fs::write(record_path(&home), text).unwrap();
            }
            assert_eq!(read_record(&record_path(&home)), None, "{what}");
            assert_eq!(load_record(&record_path(&home)), Record::default(), "{what}");
            assert_eq!(which_in_facts(&home, true, ""), MIND, "{what}");
            let _ = std::fs::remove_dir_all(&home);
        }
    }

    /// #2039 point 4: the record is written beside itself and renamed over, so a crash leaves the
    /// old one or the new one.
    #[test]
    fn the_record_is_written_whole_or_not_at_all() {
        let home = a_home("atomic");
        let path = record_path(&home);
        keep_record(&path, &Record { mind_tries: 1, ..Default::default() });
        keep_record(&path, &Record { mind_tries: 2, answered: true, ..Default::default() });
        assert_eq!(load_record(&path).mind_tries, 2);
        let beside: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(beside, ["default-mind.json"], "no temporary file is left");
        // A temporary left by a crash is not the record, and the next write replaces it.
        std::fs::write(path.with_extension("json.tmp"), "{\"tries\":").unwrap();
        assert_eq!(load_record(&path).mind_tries, 2);
        keep_record(&path, &Record { mind_tries: 3, ..Default::default() });
        assert_eq!(load_record(&path).mind_tries, 3);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// #2039 point 2: Install on the Mind's own row, while it is the default, keeps the decision.
    #[test]
    fn install_on_the_minds_row_keeps_the_decision_while_it_is_the_default() {
        let fresh = Record::default();
        let kept = Record { default: MIND.into(), mind_tries: 1, tries: MOST_TRIES, ..Default::default() };
        assert_eq!(decision_to_keep(&fresh, MIND, MIND), Some(Record { default: MIND.into(), ..Default::default() }));
        assert_eq!(decision_to_keep(&kept, MIND, MIND), None, "already kept");
        assert_eq!(decision_to_keep(&fresh, HERMES, MIND), None, "Hermes is the default here: the Mind's Install is a choice to make, not a decision to keep");
        assert_eq!(decision_to_keep(&fresh, MIND, HERMES), None, "Install on another row keeps nothing");
        // And with it kept, the Mind's own mark changes nothing.
        let home = a_home("install-row");
        keep_record(&record_path(&home), &decision_to_keep(&fresh, MIND, MIND).unwrap());
        touch(proven_marker(&home, MIND));
        assert_eq!(which_in_facts(&home, true, ""), MIND);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// #2039 point 5: the first run says the installer's reason, not "it exited 1".
    #[test]
    fn a_failed_setup_is_said_by_its_reason() {
        let started = Record { tries: MOST_TRIES, mind_tries: 1, default: MIND.into(), ..Default::default() };
        let failed = JobView {
            error: "install failed: it exited 1".into(),
            log: "starting Yantrik Mind\nYantrik Mind would not start (journalctl -u yantrik-mind)\n".into(),
            ..Default::default()
        };
        assert_eq!(words(MIND, &started, false, Some(&failed)), "Yantrik Mind would not start (journalctl -u yantrik-mind)");
        let quiet = JobView { error: "install failed: it exited 1".into(), ..Default::default() };
        assert_eq!(words(MIND, &started, false, Some(&quiet)), "install failed: it exited 1", "a job that said nothing keeps its error");
    }

    /// #2039 point 6: a rollback to a shell that reads only `tries` finds no try left for any start.
    #[test]
    fn an_older_shell_finds_nothing_to_start_after_the_mind_was_tried() {
        let m = Fake { mind: true, picked: true, ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::Started);
        let record = m.record();
        assert_eq!((record.mind_tries, record.default.as_str()), (1, MIND));
        // The older shell's rule, as it was (begin before #2039): a first run starts at 0, a restart at 1 only.
        let old_first_run = record.tries == 0;
        let old_restart = record.tries > 0 && record.tries < MOST_TRIES;
        assert!(!old_first_run && !old_restart, "tries = {}", record.tries);
        // Hermes keeps counting in the old field, as before.
        let h = picked();
        begin(&h, When::FirstRun);
        assert_eq!((h.record().tries, h.record().mind_tries), (1, 0));
    }

    /// #2039 point 5: a locked desktop is not a failed try.
    #[test]
    fn a_locked_desktop_uses_up_no_try_and_is_asked_again() {
        let m = Fake { mind: true, picked: true, locked: true, ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::Locked);
        assert_eq!((m.installs.get(), m.record()), (0, Record::default()));
    }

    /// "Not now" at the model step: nothing is installed or counted, and the Mind's row says no model is picked.
    #[test]
    fn after_not_now_the_minds_row_says_no_model_is_picked_at_every_start() {
        let m = Fake { mind: true, ..Default::default() };
        assert_eq!(begin(&m, When::Restart), Outcome::NoModel);
        assert_eq!(*m.refused.borrow(), [MIND_SAYS.no_model]);
        assert_eq!(m.record(), Record::default());
        // Hermes's row is not told anything it was not told before: a Hermes default restarts silently.
        let h = Fake::default();
        assert_eq!(begin(&h, When::Restart), Outcome::NotAgain);
        assert!(h.refused.borrow().is_empty());
    }

    fn which_in_facts(home: &Path, on_image: bool, chosen: &str) -> &'static str {
        default_for(&facts(home, on_image, chosen, false))
    }

    #[test]
    fn the_mind_is_set_up_with_no_download_no_internet_and_no_waiting_for_a_sentence() {
        // Offline, and the first run has drawn nothing: neither stops it.
        let m = Fake { mind: true, picked: true, offline: true, unshown: Cell::new(true), ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::Started);
        assert_eq!(m.installs.get(), 1);
        assert!(m.refused.borrow().is_empty());
        assert_eq!(m.record().default, MIND, "kept with the try, for the Mind's own marks and for yantrik-update");
        assert_eq!(m.record().mind_tries, 1);
        // A restart carries on once, as for Hermes, and a proven one is left alone.
        m.installing.set(false);
        assert_eq!(begin(&m, When::Restart), Outcome::Started);
        m.installing.set(false);
        assert_eq!(begin(&m, When::Restart), Outcome::NotAgain);
    }

    #[test]
    fn a_hermes_default_keeps_all_its_waiting_and_never_keeps_the_mind_as_decided() {
        let m = Fake { picked: true, offline: true, unshown: Cell::new(true), ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::NotShown);
        m.unshown.set(false);
        assert_eq!(begin(&m, When::FirstRun), Outcome::Offline);
        assert_eq!(*m.refused.borrow(), [NO_INTERNET]);
        assert_eq!(m.record().default, "");
    }

    #[test]
    fn no_model_is_said_in_the_minds_own_words_and_nothing_falls_back_to_hermes() {
        let m = Fake { mind: true, ..Default::default() };
        assert_eq!(begin(&m, When::FirstRun), Outcome::NoModel);
        assert_eq!(*m.refused.borrow(), [MIND_SAYS.no_model]);
        assert!(MIND_SAYS.no_model.starts_with("Yantrik Mind was not set up"));
        assert_eq!((m.installs.get(), m.record().tries, m.record().default.as_str()), (0, 0, ""), "nothing was tried");
        // The unit would not start: the job's reason is the row's, and nothing else is started.
        let failing = Fake { mind: true, picked: true, fails: true, ..Default::default() };
        assert!(matches!(begin(&failing, When::FirstRun), Outcome::Failed(_)));
        assert_eq!(failing.installs.get(), 0);
    }

    #[test]
    fn the_minds_sentences_announce_no_download() {
        let fresh = Record::default();
        let started = Record { tries: MOST_TRIES, mind_tries: 1, default: MIND.into(), ..Default::default() };
        assert_eq!(words(MIND, &fresh, false, None), "", "nothing to say before the pick: nothing is downloaded");
        assert_eq!(words(MIND, &started, false, None), MIND_SAYS.setting_up);
        assert_eq!(words(MIND, &started, true, None), "Yantrik Mind is ready; it answers from now on.");
        for line in [MIND_SAYS.setting_up, MIND_SAYS.ready, MIND_SAYS.no_model] {
            assert!(line.contains("Yantrik Mind") && !line.contains("Hermes") && !line.contains("GB") && !line.contains("minutes") && !line.contains("internet"), "{line}");
        }
        assert!(!MIND_SAYS.downloads && HERMES_SAYS.downloads);
        assert_eq!(says(MIND), &MIND_SAYS);
        assert_eq!(says(HERMES), &HERMES_SAYS);
        // The sentence that waits for a screen is Hermes's alone.
        let before = SENTENCE_SHOWN.load(Ordering::SeqCst);
        published("");
        assert_eq!(SENTENCE_SHOWN.load(Ordering::SeqCst), before);
    }
}
