//! What minds this machine could have, and what each one is still waiting for.
//!
//! "A harness exists because it is attached" is the right rule for the *answering* list — you
//! cannot talk to a mind that is not there — and it was the wrong rule for the Settings page. A
//! harness that had never been installed, or whose unit had died with a shell restart, was
//! simply absent from Settings → Minds. To the person the minds the image ships were just
//! *gone*: no hint that they exist, that one needs an `npm install`, that another needs a config
//! file, that a third only needs its unit started.
//!
//! So this module reads the manifests the image stages beside each harness's code
//! (`/opt/yantrik/share/harnesses/<id>/harness.yaml`) and works out, for every one of them, the
//! single next thing to do:
//!
//! | state | what it means | what the row offers |
//! |---|---|---|
//! | Not installed | something on `requires` is missing | *Install*, when the manifest has a command |
//! | Installing | that command is running right now | its output, streaming |
//! | Needs setup | installed, but a file only the person can write is not there | the path, and nothing in it |
//! | Ready | everything is there and the unit is not running | *Start* |
//! | Starting up | the unit is running and nothing has attached yet | a spinner |
//! | Would not start | the unit gave up | the last lines of its journal |
//! | Attached | it is here and can answer | *Use this* |
//! | Answering | it is the one talking | — |
//!
//! # Two lists, on purpose
//!
//! This is not the picker. The quick switcher and `use_harness` still work off the attach
//! registry alone, because only an attached mind can be handed a turn; offering "Pi" in the
//! switcher while Pi is not installed would be offering a button that cannot work. This list is
//! the one a person opens *because* a mind is missing, and it knows what the machine can offer.
//!
//! # Nothing here reads a credential
//!
//! A manifest names a file and may name an environment variable. Neither is ever opened: a
//! "Needs setup" row says `~/.config/yantrik/deepseek.json` and stops there. There is a test
//! that writes a key into a fixture config and asserts no field of any row contains it.
//!
//! The one thing here that carries text the desktop did not write is the journal of a unit that
//! failed, and that is the harness's own output. Each of them redacts its credential before it
//! reaches a log — `harnesses/deepseek` has a test that drives the whole loop against a server
//! which echoes the key back and asserts it appears nowhere — which is where that guarantee
//! belongs, because only the harness knows which of its strings is a key.
//!
//! # Why the gathering is separate from the deciding
//!
//! [`Machine`] is every fact about the machine — manifests found, what is on `PATH`, which
//! config files exist, what systemd says, which jobs this shell is running — and [`rows`] is a
//! pure function of it. So every state above is tested against a fixture directory, with no
//! systemd, no network and no compositor.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use yantrik_harness::Entry;

/// The file the desktop looks for in each harness's directory.
pub const MANIFEST: &str = "harness.yaml";

/// Where an installed machine stages the harness sources.
pub const SHARE: &str = "/opt/yantrik/share/harnesses";

/// How many lines of a job's output, or of a dead unit's journal, a row carries.
///
/// A row is a card on a settings page, not a log viewer. Enough to see what npm is doing or why
/// a unit gave up, and the README names `journalctl` for the rest.
pub const LOG_LINES: usize = 6;

// ── The manifest ────────────────────────────────────────────────────

/// One harness, as the file beside its code describes it.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// One line about what it is. Only used until it attaches: after that the harness's own
    /// account of itself is better, because it knows which model it actually loaded.
    #[serde(default)]
    pub detail: String,
    /// Where to read more, relative to the manifest's own directory.
    #[serde(default)]
    pub docs: String,
    /// The `systemctl --user` unit that starts it. Empty for a harness that something else
    /// starts — Hermes is a plugin inside its own gateway.
    #[serde(default)]
    pub unit: String,
    /// The unit is a system service under its own account, not one of the person's user units
    /// (Yantrik Mind, #411). It is read from the system manager, and started and stopped by root's
    /// updater (`yantrik-update harness start|stop <id>`), never by `systemctl --user`.
    #[serde(default)]
    pub system: bool,
    /// Must all be there before the unit can do anything at all.
    #[serde(default)]
    pub requires: Vec<Need>,
    /// Must all be there before it can work, and only the person can put them there.
    #[serde(default)]
    pub setup: Vec<Need>,
    #[serde(default)]
    pub install: Option<Install>,
    /// The harness's own interactive setup — choosing its model, signing in — run in a terminal
    /// the person types into. Hermes's `hermes model`, OpenClaw's `openclaw onboard`: each
    /// harness keeps its own settings, and this is its own way of asking for them.
    #[serde(default)]
    pub configure: Option<Configure>,
    /// How large a request this harness sends first (#1519); 0 when it declares none. Part of
    /// the parsed manifest so reading it is a lookup, not a second read of the file (#1615).
    #[serde(default)]
    pub request_tokens: u64,
    /// The directory this was read from. Not in the file; filled in by [`read_manifest`] so
    /// `file:` needs and `{dir}` in an install command resolve without a second lookup.
    #[serde(skip)]
    pub dir: PathBuf,
}

/// One thing that has to exist. Exactly one of the three fields is set.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Need {
    /// A binary that must be on `PATH`.
    #[serde(default)]
    pub binary: String,
    /// A file: relative to the manifest's directory, absolute, or under `~`.
    #[serde(default)]
    pub file: String,
    /// A file in the person's own config directory — `~/.config/yantrik/<config>`. Sugar, so no
    /// manifest has to spell that path out and get it slightly wrong.
    #[serde(default)]
    pub config: String,
    /// Why it is needed, in words a person can act on.
    #[serde(default)]
    pub why: String,
}

impl Need {
    /// What to call it on screen.
    fn subject(&self, machine: &Machine, dir: &Path) -> String {
        if !self.binary.is_empty() {
            return self.binary.clone();
        }
        if !self.config.is_empty() {
            return display_path(&machine.config_dir.join(&self.config), &machine.home);
        }
        display_path(&self.resolve(machine, dir), &machine.home)
    }

    /// The path this need points at, or an empty path for a `binary:` need.
    fn resolve(&self, machine: &Machine, dir: &Path) -> PathBuf {
        if !self.config.is_empty() {
            return machine.config_dir.join(&self.config);
        }
        if self.file.is_empty() {
            return PathBuf::new();
        }
        if let Some(rest) = self.file.strip_prefix("~/") {
            return machine.home.join(rest);
        }
        let path = Path::new(&self.file);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            dir.join(path)
        }
    }

    fn met(&self, machine: &Machine, dir: &Path) -> bool {
        if !self.binary.is_empty() {
            let dirs = &machine.path_dirs;
            return if machine.fresh_search { crate::programs::found(dirs, &self.binary) } else { crate::programs::found_kept(dirs, &self.binary) };
        }
        let path = self.resolve(machine, dir);
        !path.as_os_str().is_empty() && path.exists()
    }
}

/// How to install what `requires` is missing.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Install {
    /// Run through `sh -lc`, as the person, with its output streamed into the row. `{dir}` is
    /// the manifest's own directory, so one command works from the image and from a checkout.
    /// It is filled in already quoted, so a manifest writes `{dir}` bare, never inside quotes.
    pub command: String,
    /// The present participle for the row while it runs: "fetching …".
    #[serde(default)]
    pub doing: String,
}

impl Install {
    /// The command with `{dir}` filled in, single-quoted: a directory whose name had a `"`, a
    /// `$` or a backtick in it would otherwise have been shell syntax in a command run as the
    /// person.
    pub fn command_in(&self, dir: &Path) -> String {
        self.command.replace("{dir}", &shell_quote(&dir.display().to_string()))
    }
}

/// A harness's own interactive setup, opened in a terminal.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Configure {
    /// Run through `sh -lc`, as the person, in a terminal they type into. `{dir}` as for
    /// [`Install::command`].
    pub command: String,
    /// The button: "Choose model".
    pub label: String,
    /// The terminal window's title: "Choose Hermes's model".
    #[serde(default)]
    pub title: String,
}

impl Configure {
    pub fn command_in(&self, dir: &Path) -> String {
        self.command.replace("{dir}", &shell_quote(&dir.display().to_string()))
    }
}

// ── What the machine says ───────────────────────────────────────────

/// What systemd says about one unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unit {
    /// systemd can see a unit file by this name.
    pub loaded: bool,
    /// Active, or on its way there. A harness under `Restart=on-failure` spends its restarts in
    /// `activating`, and calling that "stopped" would flicker the row once every five seconds.
    pub active: bool,
    /// It tried and gave up.
    pub failed: bool,
    pub enabled: bool,
    /// The last few lines of its journal. Read only when it failed — there is no reason to spawn
    /// `journalctl` for a unit that is doing fine.
    pub log: String,
}

/// What a job was asked to do. The two fail differently enough to be worth distinguishing: an
/// install that fails is a package that is not there, a start that fails is a unit that would
/// not run — and while they are going, one row says "installing" and the other "starting up".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JobKind {
    #[default]
    Install,
    Start,
}

impl JobKind {
    pub fn verb(self) -> &'static str {
        match self {
            JobKind::Install => "install",
            JobKind::Start => "start",
        }
    }
}

/// A job this shell is running for one harness, as a row needs to see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobView {
    pub kind: JobKind,
    /// `true` while it is still going.
    pub running: bool,
    /// What it is doing, for the row: "fetching @earendil-works/pi-coding-agent".
    pub doing: String,
    /// The tail of its output, oldest line first.
    pub log: String,
    /// Set when it exited non-zero. A failed install that went quiet is a person clicking the
    /// button again and again.
    pub error: String,
}

/// Every fact the rows are derived from, gathered once.
#[derive(Debug, Clone, Default)]
pub struct Machine {
    /// Manifests found, keyed by id.
    pub manifests: std::sync::Arc<HashMap<String, Manifest>>,
    /// `~/.config/yantrik`, where the files a person writes live.
    pub config_dir: PathBuf,
    /// What `~` means in a manifest path.
    pub home: PathBuf,
    /// The directories of `PATH`.
    pub path_dirs: Vec<PathBuf>,
    /// Keyed by unit name, for the units the manifests name.
    pub units: HashMap<String, Unit>,
    /// Keyed by harness id.
    pub jobs: HashMap<String, JobView>,
    /// Yantrik Mind is on this machine ([`MIND_PROGRAM`]). The nightly may be built without it
    /// (`YANTRIK_ISO_WITHOUT_MIND=1`), and then it is no row at all until it attaches: it has no
    /// installer a person can run from here, so a row could only be a dead end.
    pub mind_installed: bool,
    /// Look for programs on disk now, not in the kept answer of [`crate::programs::found_kept`].
    /// A row that is only drawn leaves this off; a decision (`wire/harness.rs::row_refusal`) sets it.
    pub fresh_search: bool,
    /// The mind that answers for a person who never chose one (`default_mind::which_in`): its row says
    /// so. Empty marks none.
    pub default_mind: &'static str,
}

/// Where the image puts Yantrik Mind when it carries it (deploy/yantrik-os/build-debian-iso.sh).
pub const MIND_PROGRAM: &str = "/opt/yantrik-mind/bin/yantrik-mind";

// ── The states a row can be in ──────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Something on `requires` is missing.
    NotInstalled,
    /// The install command is running right now.
    Installing,
    /// Installed, but a file only the person can write is not there.
    NeedsSetup,
    /// Everything is there; its unit is not running.
    Ready,
    /// The unit is running and nothing has attached under this id yet.
    Starting,
    /// The unit tried and gave up.
    Failed,
    /// It is attached and can be handed a turn.
    Attached,
    /// It is the one answering.
    Answering,
}

impl State {
    /// What the pill on the row reads.
    pub fn label(self) -> &'static str {
        match self {
            State::NotInstalled => "not installed",
            State::Installing => "installing",
            State::NeedsSetup => "needs setup",
            State::Ready => "ready to start",
            State::Starting => "starting up",
            State::Failed => "would not start",
            State::Attached => "attached",
            State::Answering => "answering",
        }
    }

    /// The name a caller on the control surface matches on. Stable, unspaced, and deliberately
    /// not the label — one is read by a person and the other by a program.
    pub fn key(self) -> &'static str {
        match self {
            State::NotInstalled => "not_installed",
            State::Installing => "installing",
            State::NeedsSetup => "needs_setup",
            State::Ready => "ready",
            State::Starting => "starting",
            State::Failed => "failed",
            State::Attached => "attached",
            State::Answering => "answering",
        }
    }

    /// Whether a mind in this state can be handed a turn. Only attachment can make this true —
    /// it is the same rule the picker has always had, written once.
    pub fn can_answer(self) -> bool {
        matches!(self, State::Attached | State::Answering)
    }
}

/// One line of the Settings list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    /// What it says it is: the harness's own word while it is attached, the manifest's before.
    pub detail: String,
    pub state: State,
    /// The one thing to do next, in a sentence. Empty when there is nothing to do.
    pub need: String,
    /// Streaming output, or a dead unit's last journal lines. Never a credential.
    pub log: String,
    /// A job this shell started is running for it. What the row's spinner is for.
    pub busy: bool,
    pub builtin: bool,
    pub active: bool,
    pub attached: bool,
    pub tools: bool,
    pub memory: bool,
    pub can_install: bool,
    pub can_start: bool,
    /// The label of the button that opens the harness's own setup, or empty for none. Offered
    /// once it is installed, and after it attaches too: changing a model is as ordinary as
    /// choosing the first one.
    pub configure: String,
    /// Which provider the harness was given from the person's saved ones, or that it keeps its
    /// own settings. Empty for a harness that cannot be given one (crate::provider_handoff).
    pub provider_line: String,
    /// It can be given a saved provider: it has an adapter and it is installed.
    pub can_assign_provider: bool,
    /// "Use a provider" applies to it: a saved provider can be written into its own file. The
    /// others take Yantrik models only (`can_assign_provider`).
    pub can_use_saved: bool,
    /// It was given one here, and Revert would put its own file back.
    pub can_revert_provider: bool,
    pub unit: String,
    /// Where to read more. A path, because it is a file on this machine.
    pub docs: String,
    /// The mind that answers for a person who never chose one (`default_mind::default_for`).
    pub default: bool,
    /// What the install button says: "Install again" once an install has said why it did not.
    pub install_label: String,
}

// ── Deriving the rows ───────────────────────────────────────────────

/// The Settings list: the built-in minds, then every manifest, then anything attached that no
/// manifest claims.
///
/// `minds` is the attach registry — [`yantrik_harness::Host::list`]. It wins over everything: a
/// harness that is attached is working, whatever a manifest thinks is missing, and saying "not
/// installed" about a mind that is answering would be the same bug the other way round.
pub fn rows(machine: &Machine, minds: &[Entry]) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();

    // The built-ins first. They are compiled into the shell, so they have no manifest, nothing
    // to install and nothing to start.
    for entry in minds.iter().filter(|e| e.builtin) {
        out.push(Row {
            id: entry.id.clone(),
            name: entry.name.clone(),
            detail: entry.detail.clone().unwrap_or_default(),
            state: if entry.active { State::Answering } else { State::Attached },
            need: String::new(),
            log: String::new(),
            busy: false,
            builtin: true,
            active: entry.active,
            attached: true,
            tools: entry.capabilities.tools,
            memory: entry.capabilities.memory,
            can_install: false,
            can_start: false,
            configure: String::new(),
            provider_line: crate::provider_handoff::row_line(&machine.home, &entry.id),
            can_assign_provider: crate::provider_handoff::adapter_for(&entry.id).is_some(),
            can_use_saved: false,
            can_revert_provider: crate::provider_handoff::marker_shown(&machine.home, &entry.id).is_some(),
            unit: String::new(),
            docs: String::new(),
            default: entry.id == machine.default_mind,
            install_label: String::new(),
        });
    }

    let mut ids: Vec<&String> = machine.manifests.keys().collect();
    ids.sort();
    for id in ids {
        let manifest = &machine.manifests[id];
        let attached = minds.iter().find(|e| &e.id == id);
        if id == crate::memory_grants::FIRST_PARTY_MIND && attached.is_none() && !machine.mind_installed {
            continue;
        }
        out.push(from_manifest(machine, manifest, attached));
    }

    // Whatever else is attached — a mind from its own repo, somebody's own harness, the echo
    // example. It has no manifest and needs none: it is here, and that is the whole protocol.
    let mut strays: Vec<&Entry> = minds
        .iter()
        .filter(|e| !e.builtin && !machine.manifests.contains_key(&e.id))
        .collect();
    strays.sort_by(|a, b| a.id.cmp(&b.id));
    for entry in strays {
        out.push(Row {
            id: entry.id.clone(),
            name: entry.name.clone(),
            detail: entry.detail.clone().unwrap_or_default(),
            state: if entry.active { State::Answering } else { State::Attached },
            need: String::new(),
            log: String::new(),
            busy: false,
            builtin: false,
            active: entry.active,
            attached: true,
            tools: entry.capabilities.tools,
            memory: entry.capabilities.memory,
            can_install: false,
            can_start: false,
            configure: String::new(),
            provider_line: crate::provider_handoff::row_line(&machine.home, &entry.id),
            can_assign_provider: crate::provider_handoff::adapter_for(&entry.id).is_some(),
            can_use_saved: false,
            can_revert_provider: crate::provider_handoff::marker_shown(&machine.home, &entry.id).is_some(),
            unit: String::new(),
            docs: String::new(),
            default: entry.id == machine.default_mind,
            install_label: String::new(),
        });
    }

    out
}

fn from_manifest(machine: &Machine, manifest: &Manifest, attached: Option<&Entry>) -> Row {
    let job = machine.jobs.get(&manifest.id);
    let unit = machine.units.get(&manifest.unit).cloned().unwrap_or_default();
    let dir = manifest.dir.as_path();

    // The image supplies the Mind. A missing per-user first-attach stamp
    // does not uninstall it when the person switches to a different mind.
    let bundled = manifest.id == crate::memory_grants::FIRST_PARTY_MIND && machine.mind_installed;
    let missing_require = manifest.requires.iter().find(|n| {
        let supplied = bundled && (n.file == MIND_PROGRAM || n.file == "~/.local/state/yantrik/harnesses/mind/installed");
        !supplied && !n.met(machine, dir)
    });
    let missing_setup = manifest.setup.iter().find(|n| !n.met(machine, dir));

    // Ordered by what the person has to do next, and attachment first because it is the only
    // one of these that is not an inference.
    let state = if let Some(entry) = attached {
        if entry.active {
            State::Answering
        } else {
            State::Attached
        }
    } else if let Some(job) = job.filter(|j| j.running) {
        match job.kind {
            JobKind::Install => State::Installing,
            JobKind::Start => State::Starting,
        }
    } else if missing_require.is_some() {
        State::NotInstalled
    } else if missing_setup.is_some() {
        State::NeedsSetup
    } else if unit.failed {
        State::Failed
    } else if unit.active {
        State::Starting
    } else {
        State::Ready
    };

    let mut need = match state {
        State::NotInstalled => {
            let n = missing_require.expect("state says something is missing");
            sentence(&format!("{} is not here", n.subject(machine, dir)), &n.why)
        }
        State::NeedsSetup => {
            let n = missing_setup.expect("state says something is missing");
            sentence(&format!("write {}", n.subject(machine, dir)), &n.why)
        }
        // The default mind says how long it takes and what it needs, in the words the first run
        // used when it started it.
        State::Installing if manifest.id == machine.default_mind => {
            crate::default_mind::says(&manifest.id).setting_up.to_string()
        }
        State::Installing => job
            .map(|j| {
                if j.doing.is_empty() {
                    "installing".to_string()
                } else {
                    format!("installing — {}", j.doing)
                }
            })
            .unwrap_or_default(),
        // A unit that is up but has not attached yet, or a start job still running. Both are
        // the same thing to a person: it is on its way and there is nothing to do.
        State::Starting => job
            .filter(|j| j.running && !j.doing.is_empty())
            .map(|j| j.doing.clone())
            .unwrap_or_default(),
        State::Ready if bundled => "Off. Starts when you choose it".to_owned(),
        State::Ready => {
            if manifest.unit.is_empty() {
                // Hermes: everything it needs is here, and starting it is its own gateway's
                // business. Saying "ready to start" beside no button would be a dead end.
                "everything it needs is here; it attaches when its own service runs".to_string()
            } else if unit.loaded {
                String::new()
            } else {
                // The unit file was never put where systemd looks. Worth saying, because
                // "enable --now" is about to fail with a sentence about a unit not found.
                format!("{} is not installed as a {} yet", manifest.unit, if manifest.system { "service" } else { "user unit" })
            }
        }
        State::Failed => format!("{} started and gave up", manifest.unit),
        State::Attached | State::Answering => String::new(),
    };

    // A job that failed says so wherever the row ended up: an install that fell over and then
    // went quiet is a person pressing the button again and again.
    if let Some(error) = job.map(|j| j.error.as_str()).filter(|e| !e.is_empty()) {
        need = if need.is_empty() { error.to_string() } else { format!("{error} — {need}") };
    }

    let log = match job {
        Some(job) if !job.log.is_empty() => job.log.clone(),
        _ if state == State::Failed => unit.log.clone(),
        _ => String::new(),
    };

    let busy = job.map(|j| j.running).unwrap_or(false);
    let failed = job.is_some_and(|j| !j.running && !j.error.is_empty());
    Row {
        id: manifest.id.clone(),
        name: if manifest.name.is_empty() { manifest.id.clone() } else { manifest.name.clone() },
        detail: attached
            .and_then(|e| e.detail.clone())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| manifest.detail.clone()),
        state,
        need,
        log,
        busy,
        builtin: false,
        active: attached.map(|e| e.active).unwrap_or(false),
        attached: attached.is_some(),
        tools: attached.map(|e| e.capabilities.tools).unwrap_or(false),
        memory: attached.map(|e| e.capabilities.memory).unwrap_or(false),
        can_install: !busy && state == State::NotInstalled && manifest.install.is_some(),
        // Only where there is a unit to enable, and only from a state where starting it is the
        // next thing: a harness whose config file is missing would start and immediately die.
        can_start: !busy
            && !manifest.unit.is_empty()
            && matches!(state, State::Ready | State::Failed),
        provider_line: crate::provider_handoff::row_line(&machine.home, &manifest.id),
        can_assign_provider: !busy
            && crate::provider_handoff::adapter_for(&manifest.id).is_some()
            && !matches!(state, State::NotInstalled | State::Installing),
        can_use_saved: crate::provider_handoff::adapter_for(&manifest.id).is_some_and(|a| a.takes_saved_provider()),
        can_revert_provider: crate::provider_handoff::marker_shown(&machine.home, &manifest.id).is_some(),
        configure: match &manifest.configure {
            Some(c) if !busy && !matches!(state, State::NotInstalled | State::Installing) => c.label.clone(),
            _ => String::new(),
        },
        unit: manifest.unit.clone(),
        docs: if manifest.docs.is_empty() {
            String::new()
        } else {
            display_path(&dir.join(&manifest.docs), &machine.home)
        },
        default: manifest.id == machine.default_mind,
        install_label: if failed { "Install again" } else { "Install" }.to_string(),
    }
}

/// "pi is not here — Pi itself, which npm installs per user".
fn sentence(head: &str, why: &str) -> String {
    let why = why.trim();
    if why.is_empty() {
        head.to_string()
    } else {
        format!("{head} — {why}")
    }
}

/// A path as a person would write it: their home as `~`, and no `..` left in the middle.
///
/// The `..` matters because a manifest may point at documentation above its own directory, and
/// `/opt/yantrik/share/harnesses/hermes/../../docs/harness.md` on a settings card is a path
/// nobody can read at a glance. Cleaned lexically rather than with `canonicalize`, which would
/// touch the disk and fail on a file that is not there — and a path we are about to say is
/// missing is exactly the case that matters.
fn display_path(path: &Path, home: &Path) -> String {
    use std::path::Component;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    let mut prefix = String::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // Only a real name can be cancelled. A leading `../..` in a relative path stays,
                // because dropping it would change where the path points.
                if parts.last().map(|last| last != "..").unwrap_or(false) {
                    parts.pop();
                } else {
                    parts.push("..".into());
                }
            }
            Component::RootDir => prefix = "/".to_string(),
            Component::Prefix(p) => prefix = p.as_os_str().to_string_lossy().to_string(),
            Component::Normal(name) => parts.push(name.to_os_string()),
        }
    }
    let joined: PathBuf = parts.iter().collect();
    let cleaned = PathBuf::from(prefix).join(joined);

    if home.as_os_str().is_empty() {
        return cleaned.display().to_string();
    }
    match cleaned.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => cleaned.display().to_string(),
    }
}

// ── Reading the machine ─────────────────────────────────────────────

/// Where `<id>/harness.yaml` is looked for, in order. The first directory that has a manifest
/// for an id wins, so a checkout can shadow the image without moving anything.
pub fn roots() -> Vec<PathBuf> {
    // Computed once: the environment and the binary's path do not change under a running shell,
    // and `current_exe` is a `readlink` of `/proc/self/exe` each time (#1615).
    static ROOTS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(compute_roots).clone()
}

fn compute_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("YANTRIK_HARNESSES_DIR") {
        if !dir.trim().is_empty() {
            out.push(PathBuf::from(dir));
        }
    }
    // Beside the binary, which is how a relocated install finds everything else it ships.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin) = exe.parent() {
            out.push(bin.join("../share/harnesses"));
        }
    }
    out.push(PathBuf::from(SHARE));
    // A checkout, run from its root — in a debug build only. The shell's working directory on an
    // installed machine is the person's home, where `harnesses/` is an ordinary folder anything
    // with the person's file access can write. A manifest planted there named a harness, and an
    // install command, that nobody shipped. A checkout that wants a release build to read it
    // says so with YANTRIK_HARNESSES_DIR.
    if cfg!(debug_assertions) {
        out.push(PathBuf::from("harnesses"));
    }
    out
}

fn home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Where a person's own systemd user units live — the directory each README says to copy a unit
/// into. `XDG_CONFIG_HOME` is honoured because systemd honours it.
pub fn user_unit_dir() -> PathBuf {
    match std::env::var("XDG_CONFIG_HOME") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir).join("systemd/user"),
        _ => home().join(".config/systemd/user"),
    }
}

/// Read every manifest the roots offer. A directory with no manifest is not a harness — `lib`
/// is shared Python and `tests` is a test suite, and neither belongs in the picker.
pub fn read_manifests(roots: &[PathBuf]) -> HashMap<String, Manifest> {
    let mut out: HashMap<String, Manifest> = HashMap::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            match read_manifest(&dir) {
                Ok(Some(manifest)) => {
                    out.entry(manifest.id.clone()).or_insert(manifest);
                }
                Ok(None) => {}
                // A manifest we cannot parse is worth one line in the log and no more: the rest
                // of the page is still true, and a settings screen that refuses to draw because
                // one file has a typo in it is worse than a screen with one harness missing.
                Err(e) => tracing::warn!(dir = %dir.display(), error = %e, "unreadable harness manifest"),
            }
        }
    }
    out
}

/// How often the table checks whether a manifest changed. An install or an edit shows up within
/// this long; nothing between two checks touches the disk. Polling modification times, rather
/// than invalidating from the install and remove paths, because a manifest also changes by
/// `git pull` or a package upgrade, which no code in the shell sees.
pub const RELOAD_WINDOW: std::time::Duration = std::time::Duration::from_secs(5);

/// A file or directory as the sweep saw it: its modification time and its length. The length too,
/// because a manifest rewritten in the same timestamp tick (1 s on some mounts, 2 s on FAT, WSL
/// drvfs) keeps its mtime and usually not its size.
type Seen = Option<(std::time::SystemTime, u64)>;
type Stamp = Vec<(PathBuf, Seen)>;

/// The modification time of each root, each harness directory and each manifest: what changes
/// when a manifest is added, removed or edited.
fn stamp_of(roots: &[PathBuf]) -> Stamp {
    let mtime = |p: &Path| std::fs::metadata(p).ok().and_then(|m| m.modified().ok().map(|t| (t, m.len())));
    let mut out = Stamp::new();
    for root in roots {
        out.push((root.clone(), mtime(root)));
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            let file = dir.join(MANIFEST);
            out.push((dir.clone(), mtime(&dir)));
            out.push((file.clone(), mtime(&file)));
        }
    }
    out.sort();
    out
}

#[derive(Default)]
struct TableState {
    table: std::sync::Arc<HashMap<String, Manifest>>,
    /// `None` until the first load, and again after [`ManifestTable::invalidate`].
    stamp: Option<Stamp>,
    checked: Option<std::time::Instant>,
    /// The ticket of the sweep whose table is stored: an older one never replaces a newer one.
    ticket: u64,
}

/// Clears the "a reload is running" flag when the reload ends, however it ends: a parse that
/// panics on a worker must not leave the table unable to reload for the rest of the run.
struct ReloadGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for ReloadGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// The parsed manifests, kept, and read again only when one has changed.
///
/// The lock is held only to read or swap the `Arc`: the stat sweep and the read of the files
/// happen outside it, so a thread that is reloading never makes another wait on a disk read.
///
/// Two kinds of reader (#1615):
/// * a decision that happens once (freezing the agents, a refusal on a person's action, what an
///   install just did) calls [`fresh`](Self::fresh): the stat sweep runs for that call, whatever
///   the window, and a changed manifest is parsed;
/// * a reader on a timer calls [`cached`](Self::cached): it gets the kept table at once, and a
///   reload past the window is done by a worker thread, never by the caller.
pub struct ManifestTable {
    roots: Vec<PathBuf>,
    state: std::sync::Mutex<TableState>,
    reloading: std::sync::atomic::AtomicBool,
    loads: std::sync::atomic::AtomicUsize,
    tickets: std::sync::atomic::AtomicU64,
}

impl ManifestTable {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots, state: Default::default(), reloading: Default::default(), loads: Default::default(), tickets: Default::default() }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, TableState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many times the manifests were read in full. Tests assert on it.
    pub fn loads(&self) -> usize {
        self.loads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The manifests as they are on disk now: the stat sweep runs, and a changed manifest is read.
    /// For a caller that decides something once. Not for a timer, and not for the UI thread.
    pub fn fresh(&self, now: std::time::Instant) -> std::sync::Arc<HashMap<String, Manifest>> {
        // Taken before the sweep: of two sweeps, the one that started later holds the newer disk.
        let ticket = self.tickets.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        let stamp = stamp_of(&self.roots);
        {
            let mut state = self.lock();
            if state.stamp.as_ref() == Some(&stamp) {
                state.checked = Some(now);
                return state.table.clone();
            }
        }
        let table = std::sync::Arc::new(read_manifests(&self.roots));
        self.loads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut state = self.lock();
        if ticket > state.ticket {
            state.table = table;
            state.stamp = Some(stamp);
            state.ticket = ticket;
        }
        state.checked = Some(now);
        state.table.clone()
    }

    /// Mark the table out of date, so the next read of either kind loads again. Called when an
    /// install or a remove has finished: the screen that made the change sees it at once.
    pub fn invalidate(&self) {
        self.lock().stamp = None;
    }

    /// The kept table, and whether a reload is due: the window has passed (or the table was
    /// invalidated) and no other thread is already reloading. A `true` claims the reload, which
    /// the caller must then run by calling [`fresh`](Self::fresh). `None` for the table means it
    /// has never been loaded.
    pub fn peek(&self, now: std::time::Instant) -> (Option<std::sync::Arc<HashMap<String, Manifest>>>, bool) {
        let (table, loaded, stale) = {
            let state = self.lock();
            let aged = state.checked.map_or(true, |at| now.saturating_duration_since(at) >= RELOAD_WINDOW);
            (state.table.clone(), state.checked.is_some(), aged || state.stamp.is_none())
        };
        let claim = stale
            && self
                .reloading
                .compare_exchange(false, true, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire)
                .is_ok();
        (loaded.then_some(table), claim)
    }
}

fn table() -> &'static ManifestTable {
    static TABLE: std::sync::OnceLock<ManifestTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| ManifestTable::new(roots()))
}

/// Every manifest this machine has: the one table every caller reads (the picker, the panel,
/// the request sizes, the freeze, the Settings list). For a reader on a timer, or the UI thread:
/// it returns the kept table at once and never waits on a disk read, except the very first call
/// of a run, which loads (once) because there is nothing yet to return. A reload past the
/// [`RELOAD_WINDOW`] is done on a worker thread; the caller gets the table it had.
pub fn manifests() -> std::sync::Arc<HashMap<String, Manifest>> {
    let t = table();
    let now = std::time::Instant::now();
    match t.peek(now) {
        (None, claim) => {
            // The first load of the run, here and now. If this call also claimed a reload, it is
            // this call's to release.
            let _clear = claim.then(|| ReloadGuard(&t.reloading));
            t.fresh(now)
        }
        (Some(kept), claim) => {
            if claim {
                // The claimer releases the claim, however its reload ends; `fresh()` called by a
                // decision or by `invalidate()` has claimed nothing and so releases nothing.
                let spawned = std::thread::Builder::new().name("manifest-table".into()).spawn(move || {
                    let _clear = ReloadGuard(&table().reloading);
                    table().fresh(std::time::Instant::now());
                });
                if spawned.is_err() {
                    t.reloading.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            kept
        }
    }
}

/// The manifests as they are on disk now, for a decision that happens once: the freeze and thaw
/// of private mode, a refusal of a model for a harness, what an install has just done. Runs the
/// stat sweep on the calling thread, so call it from a worker or from an action's own thread.
pub fn manifests_fresh() -> std::sync::Arc<HashMap<String, Manifest>> {
    table().fresh(std::time::Instant::now())
}

/// An install or a remove has finished: the table is read again now, so the screen that made the
/// change, and the next reader of either kind, see it. Call it from the job's own thread.
pub fn invalidate() {
    crate::programs::forget();
    let t = table();
    t.invalidate();
    t.fresh(std::time::Instant::now());
}

/// Read one directory's manifest, or `Ok(None)` when it has none.
pub fn read_manifest(dir: &Path) -> Result<Option<Manifest>, String> {
    let path = dir.join(MANIFEST);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut manifest: Manifest = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
    if manifest.id.trim().is_empty() {
        return Err("no `id` in the manifest".to_string());
    }
    // An id is what a person types into `use_harness`, so the same rule the protocol enforces on
    // attach applies here: no spaces, no surprises.
    if manifest.id.contains(char::is_whitespace) {
        return Err(format!("`{}` is not usable as an id — it has a space in it", manifest.id));
    }
    manifest.dir = dir.to_path_buf();
    Ok(Some(manifest))
}

/// Where a harness's installer puts its command: `~/.local/bin`, the one directory every
/// installer in harnesses/lib/install uses, and the one each harness's unit puts on its PATH.
///
/// Named here once because the desktop has to look in it too. A session manager does not read
/// `~/.profile`, so the desktop's own PATH usually lacks it — and a row that went on saying
/// "hermes is not here" after its Install button had just put hermes there is the bug this fixes.
pub fn user_bin_dir(home: &Path) -> PathBuf {
    home.join(".local/bin")
}

/// Where to look for a harness's program: the shell's one answer ([`crate::programs`]), which the
/// accounts use too, so a program is installed for both or for neither.
pub fn path_dirs() -> Vec<PathBuf> {
    crate::programs::search_dirs(&std::env::var("PATH").unwrap_or_default(), &home())
}

/// [`user_bin_dir`] put first on PATH, as shell, for the front of every install or start job —
/// so a job finds what an earlier job installed (the Node that Pi's install fetched, say). In
/// the command rather than the environment, because the job is a login shell and Debian's
/// /etc/profile sets PATH from scratch.
pub const JOB_PATH_PRELUDE: &str = r#"PATH="$HOME/.local/bin:$PATH"; export PATH; "#;

/// Minimal single-quoting, for paths and unit names that go into a shell line.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}


/// Ask systemd about every unit the manifests name, in one call.
///
/// One `systemctl show` with every unit on the command line rather than one per harness: this is
/// read on a timer while the page is open, and four process spawns every couple of seconds on an
/// idle desktop is exactly the kind of thing that turns up later as a battery complaint.
pub fn read_units(units: &[String]) -> HashMap<String, Unit> {
    read_units_in(true, units)
}

/// [`read_units`] for the person's user manager (`user`) or for the system's.
pub fn read_units_in(user: bool, units: &[String]) -> HashMap<String, Unit> {
    let mut out: HashMap<String, Unit> = HashMap::new();
    if units.is_empty() {
        return out;
    }
    let mut command = std::process::Command::new("systemctl");
    if user {
        command.arg("--user");
    }
    let output = command
        .arg("show")
        .args(units)
        .arg("--property=Id,LoadState,ActiveState,SubState,UnitFileState")
        .output();
    let text = match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).to_string(),
        // No user systemd (a container, a checkout on a developer's machine) is not an error to
        // report: every row simply says what it needs rather than what its unit is doing.
        Ok(_) | Err(_) => return out,
    };

    for block in text.split("\n\n") {
        let mut fields: HashMap<&str, &str> = HashMap::new();
        for line in block.lines() {
            if let Some((key, value)) = line.split_once('=') {
                fields.insert(key.trim(), value.trim());
            }
        }
        let Some(id) = fields.get("Id").copied().filter(|i| !i.is_empty()) else { continue };
        let active = fields.get("ActiveState").copied().unwrap_or("");
        let unit = Unit {
            loaded: fields.get("LoadState").copied().unwrap_or("") == "loaded",
            active: matches!(active, "active" | "activating" | "reloading"),
            failed: active == "failed",
            enabled: fields.get("UnitFileState").copied().unwrap_or("") == "enabled",
            log: if active == "failed" { journal(id, user) } else { String::new() },
        };
        out.insert(id.to_string(), unit);
    }
    out
}

/// The last lines of a unit's journal, for a row that has to say why it gave up.
fn journal(unit: &str, user: bool) -> String {
    let mut command = std::process::Command::new("journalctl");
    if user {
        command.arg("--user");
    }
    let output = command
        .args(["-u", unit, "-n"])
        .arg(LOG_LINES.to_string())
        .args(["--no-pager", "-o", "cat"])
        .output();
    match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => String::new(),
    }
}

/// How long a gathered [`Machine`] is reused before the disk and systemd are asked again.
///
/// Two callers want this: the Settings page, on a two-second timer while it is open, and a mind
/// reading `describe shell`, which can be several times a minute while it works. Neither is a
/// reason to run `systemctl` twice in the same second, and nothing being described here changes
/// faster than a person can see. Jobs are not cached — they are passed in on every call, because
/// streamed output is the one thing on the row that has to be current.
pub const CACHE: std::time::Duration = std::time::Duration::from_secs(2);

/// Gather everything, now — or reuse what was gathered a moment ago. `jobs` comes from whatever
/// this shell has running; see `crate::harness_install`.
pub fn machine(jobs: HashMap<String, JobView>) -> Machine {
    machine_within(jobs, CACHE)
}

/// [`machine`], reusing what was gathered up to `max_age` ago. The Settings page, which a person
/// is looking at, takes the two seconds of [`CACHE`]; the gatherer that feeds the picker and the
/// panel at rest takes longer, because a unit's state is the one thing here with no cheap change
/// check: the question is a `systemctl show`, so at rest it is asked rarely.
pub fn machine_within(jobs: HashMap<String, JobView>, max_age: std::time::Duration) -> Machine {
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Machine)>> =
        std::sync::Mutex::new(None);
    // The lock is held to read or to store, never across `gather` (a `systemctl` and a directory
    // walk): a thread that is gathering must not make another wait, the UI thread least of all.
    {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, cached)) = last.as_ref() {
            if at.elapsed() < max_age {
                let mut machine = cached.clone();
                machine.jobs = jobs;
                return machine;
            }
        }
    }
    let mut machine = gather();
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), machine.clone()));
    machine.jobs = jobs;
    machine
}

fn gather() -> Machine {
    let home = home();
    let manifests = manifests();
    let names_of = |system: bool| -> Vec<String> {
        let mut names: Vec<String> = manifests
            .values()
            .filter(|m| m.system == system)
            .map(|m| m.unit.clone())
            .filter(|u| !u.is_empty())
            .collect();
        names.sort();
        names.dedup();
        names
    };
    let mut units = read_units_in(true, &names_of(false));
    units.extend(read_units_in(false, &names_of(true)));
    let mind_installed = Path::new(MIND_PROGRAM).exists();
    Machine {
        config_dir: home.join(".config/yantrik"),
        default_mind: crate::default_mind::which_in(&home, mind_installed),
        home,
        path_dirs: path_dirs(),
        units,
        manifests,
        jobs: HashMap::new(),
        mind_installed,
        fresh_search: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_harness::Capabilities;

    /// A fixture machine: one manifest directory, a config directory, a bin directory, and
    /// nothing real. Every state below is reached by adding or removing a file in it.
    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let root = std::env::temp_dir()
                .join(format!("harness-catalogue-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("share")).unwrap();
            std::fs::create_dir_all(root.join("home/.config/yantrik")).unwrap();
            std::fs::create_dir_all(root.join("bin")).unwrap();
            Fixture { root }
        }

        fn share(&self) -> PathBuf {
            self.root.join("share")
        }

        fn harness(&self, id: &str, manifest: &str) -> PathBuf {
            let dir = self.share().join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(MANIFEST), manifest).unwrap();
            dir
        }

        fn program(&self, name: &str) {
            let path = self.root.join("bin").join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }

        fn config(&self, name: &str, body: &str) {
            std::fs::write(self.root.join("home/.config/yantrik").join(name), body).unwrap();
        }

        fn machine(&self) -> Machine {
            let home = self.root.join("home");
            Machine {
                manifests: std::sync::Arc::new(read_manifests(&[self.share()])),
                config_dir: home.join(".config/yantrik"),
                home,
                path_dirs: vec![self.root.join("bin")],
                units: HashMap::new(),
                jobs: HashMap::new(),
                mind_installed: false,
                fresh_search: false,
                default_mind: "hermes",
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const PI: &str = r#"
id: pi
name: Pi
detail: The pi coding agent
docs: README.md
unit: yantrik-pi.service
requires:
  - binary: pi
    why: Pi itself, which npm installs per user
  - file: yantrik_pi.py
    why: the harness script
install:
  command: npm install -g @earendil-works/pi-coding-agent
  doing: fetching @earendil-works/pi-coding-agent
setup:
  - config: pi.json
    why: which provider and model Pi should use
"#;

    fn entry(id: &str, active: bool) -> Entry {
        Entry {
            id: id.to_string(),
            name: id.to_string(),
            detail: Some(format!("{id} says hello")),
            builtin: false,
            active,
            capabilities: Capabilities { streaming: true, tools: true, memory: false },
            pid: None,
            shared: false,
            takes_turns: true,
            says_id: id.to_string(),
        }
    }

    fn builtin() -> Entry {
        Entry {
            id: "companion".to_string(),
            name: "Yantrik Companion".to_string(),
            detail: None,
            builtin: true,
            active: true,
            capabilities: Capabilities { streaming: true, tools: true, memory: true },
            pid: None,
            shared: false,
            takes_turns: true,
            says_id: "companion".to_string(),
        }
    }

    fn row<'a>(rows: &'a [Row], id: &str) -> &'a Row {
        rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no row for {id}"))
    }

    #[test]
    fn a_harness_that_is_not_installed_is_a_row_that_says_so_and_offers_to_install() {
        // The whole defect: before this, nothing on the page mentioned Pi at all.
        let fixture = Fixture::new("not-installed");
        fixture.harness("pi", PI);
        let rows = rows(&fixture.machine(), &[builtin()]);

        let pi = row(&rows, "pi");
        assert_eq!(pi.state, State::NotInstalled);
        assert!(pi.need.contains("pi is not here"), "{}", pi.need);
        assert!(pi.need.contains("npm installs per user"), "{}", pi.need);
        assert!(pi.can_install);
        assert!(!pi.can_start, "nothing to start until it is installed");
        assert!(!pi.state.can_answer());
        // And the manifest's own line about itself, so the row is not just a complaint.
        assert_eq!(pi.detail, "The pi coding agent");
    }

    /// A drawing may show the kept answer for a minute; a decision (`fresh_search`) never does.
    #[test]
    fn a_decision_looks_for_the_program_on_disk_not_in_the_kept_answer() {
        let manifest = "id: hermes\nrequires:\n  - binary: hermes\n    why: Hermes itself\n";
        let fixture = Fixture::new("fresh-search");
        fixture.harness("hermes", manifest);
        let drawn = rows(&fixture.machine(), &[builtin()]);
        assert_eq!(row(&drawn, "hermes").state, State::NotInstalled);
        fixture.program("hermes"); // by hand: nothing told the shell
        // A drawing may still show the kept answer here, or may not: the kept answers are one
        // process-wide map, and a test running alongside this one that installs calls `forget`.
        // How long an answer is kept is tested with a clock in `programs.rs`; this test is about
        // the decision, which must never read the kept answer.
        let decided = rows(&Machine { fresh_search: true, ..fixture.machine() }, &[builtin()]);
        assert_ne!(row(&decided, "hermes").state, State::NotInstalled, "a decision sees it now");
    }

    #[test]
    fn a_harness_with_its_own_setup_offers_it_once_installed_and_not_before() {
        // Hermes installed and attached, and still could not answer: a fresh Hermes has no model,
        // and the only place to choose one was a terminal the person had to know to open.
        let manifest = "id: hermes\nrequires:\n  - binary: hermes\n    why: Hermes itself\n\
                        configure:\n  command: hermes model\n  label: Choose model\n";
        let fixture = Fixture::new("configure");
        fixture.harness("hermes", manifest);
        let before = rows(&fixture.machine(), &[builtin()]);
        assert_eq!(row(&before, "hermes").state, State::NotInstalled);
        assert_eq!(row(&before, "hermes").configure, "", "there is no Hermes yet to set up");

        fixture.program("hermes");
        crate::programs::forget(); // an install through the shell does this (`invalidate`)
        let after = rows(&fixture.machine(), &[builtin()]);
        assert_eq!(row(&after, "hermes").configure, "Choose model");
        // Still offered once it has attached: changing the model is as ordinary as choosing one.
        let attached = rows(&fixture.machine(), &[builtin(), entry("hermes", false)]);
        assert_eq!(row(&attached, "hermes").configure, "Choose model");
    }

    #[test]
    fn the_harnesses_that_ask_their_own_questions_ship_a_setup_step() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
        if !repo.exists() {
            return;
        }
        let manifests = read_manifests(&[repo]);
        let hermes = manifests["hermes"].configure.as_ref().expect("Hermes needs a model chosen");
        assert!(hermes.command.starts_with("hermes model"), "{}", hermes.command);
        assert!(hermes.command.contains("harness restart hermes"), "the running gateway must pick it up");
        assert!(manifests["openclaw"].configure.as_ref().unwrap().command.contains("openclaw onboard"));
    }

    #[test]
    fn installed_but_unconfigured_names_the_file_and_nothing_in_it() {
        let fixture = Fixture::new("needs-setup");
        let dir = fixture.harness("pi", PI);
        std::fs::write(dir.join("yantrik_pi.py"), "# harness\n").unwrap();
        fixture.program("pi");

        let rows = rows(&fixture.machine(), &[builtin()]);
        let pi = row(&rows, "pi");
        assert_eq!(pi.state, State::NeedsSetup);
        assert_eq!(pi.need, "write ~/.config/yantrik/pi.json — which provider and model Pi should use");
        assert!(!pi.can_install, "there is nothing left to install");
        assert!(!pi.can_start, "it would start and die without its config");
    }

    #[test]
    fn everything_present_and_the_unit_stopped_offers_to_start_it() {
        // The state the owner hit: Pi and DeepSeek had been started by hand and died with a
        // shell restart, and the page said nothing about a unit that merely needed starting.
        let fixture = Fixture::new("ready");
        let dir = fixture.harness("pi", PI);
        std::fs::write(dir.join("yantrik_pi.py"), "# harness\n").unwrap();
        fixture.program("pi");
        fixture.config("pi.json", "{}");

        let mut machine = fixture.machine();
        machine.units.insert(
            "yantrik-pi.service".into(),
            Unit { loaded: true, ..Default::default() },
        );

        let rows = rows(&machine, &[builtin()]);
        let pi = row(&rows, "pi");
        assert_eq!(pi.state, State::Ready);
        assert!(pi.can_start);
        assert_eq!(pi.need, "");
    }

    #[test]
    fn a_running_unit_with_nothing_attached_is_starting_up_not_missing() {
        let fixture = Fixture::new("starting");
        let dir = fixture.harness("pi", PI);
        std::fs::write(dir.join("yantrik_pi.py"), "# harness\n").unwrap();
        fixture.program("pi");
        fixture.config("pi.json", "{}");

        let mut machine = fixture.machine();
        machine.units.insert(
            "yantrik-pi.service".into(),
            Unit { loaded: true, active: true, enabled: true, ..Default::default() },
        );

        let pi = row(&rows(&machine, &[builtin()]), "pi").clone();
        assert_eq!(pi.state, State::Starting);
        assert!(!pi.can_start, "it is already going");
        assert!(!pi.state.can_answer(), "nothing has attached yet");
    }

    #[test]
    fn a_unit_that_gave_up_says_so_and_carries_its_last_log_lines() {
        let fixture = Fixture::new("failed");
        let dir = fixture.harness("pi", PI);
        std::fs::write(dir.join("yantrik_pi.py"), "# harness\n").unwrap();
        fixture.program("pi");
        fixture.config("pi.json", "{}");

        let mut machine = fixture.machine();
        machine.units.insert(
            "yantrik-pi.service".into(),
            Unit {
                loaded: true,
                failed: true,
                log: "ModuleNotFoundError: No module named 'yantrik_harness'".into(),
                ..Default::default()
            },
        );

        let pi = row(&rows(&machine, &[builtin()]), "pi").clone();
        assert_eq!(pi.state, State::Failed);
        assert!(pi.need.contains("gave up"), "{}", pi.need);
        assert!(pi.log.contains("ModuleNotFoundError"));
        assert!(pi.can_start, "it can be tried again");
    }

    #[test]
    fn attached_wins_over_everything_a_manifest_thinks_is_missing() {
        // A harness the person installed by hand somewhere else is working, and a page that told
        // them it was "not installed" while it answered their questions would be the same defect
        // with the sign flipped.
        let fixture = Fixture::new("attached");
        fixture.harness("pi", PI);
        let rows = rows(&fixture.machine(), &[builtin(), entry("pi", false)]);

        let pi = row(&rows, "pi");
        assert_eq!(pi.state, State::Attached);
        assert!(pi.state.can_answer());
        assert!(!pi.can_install);
        assert_eq!(pi.need, "");
        // What it said about itself, not what the manifest guessed.
        assert_eq!(pi.detail, "pi says hello");
    }

    #[test]
    fn the_one_answering_is_the_one_the_host_says_is_answering() {
        let fixture = Fixture::new("answering");
        fixture.harness("pi", PI);
        let rows = rows(&fixture.machine(), &[builtin(), entry("pi", true)]);
        assert_eq!(row(&rows, "pi").state, State::Answering);
        assert!(row(&rows, "pi").active);
    }

    #[test]
    fn a_listed_mind_is_attached_even_while_its_unit_says_stopped() {
        // A harness run by hand from a terminal — or by anything other than its unit — polls
        // happily while `systemctl --user show` says the unit is inactive. The registry, which
        // drops a session the moment the kernel says its process is gone (#67), is the only
        // witness that counts here: a row that preferred the unit's word would call this
        // answering mind stopped and take *Use this* away from it.
        let fixture = Fixture::new("hand-run");
        fixture.harness("pi", PI);
        let mut machine = fixture.machine();
        machine.units.insert(
            "yantrik-pi.service".into(),
            Unit { loaded: true, enabled: true, ..Default::default() },
        );

        let pi = row(&rows(&machine, &[builtin(), entry("pi", true)]), "pi").clone();
        assert_eq!(pi.state, State::Answering);
        assert!(pi.state.can_answer() && pi.attached && pi.active);
        assert_eq!(pi.need, "");
        assert_eq!(pi.detail, "pi says hello");
    }

    #[test]
    fn a_running_install_says_installing_with_its_output() {
        // The owner's words: "if not installed then show installation in progress or starting
        // up". A row that falls back to "not installed" while npm is fetching is a button that
        // looks like it did nothing.
        let fixture = Fixture::new("installing");
        fixture.harness("pi", PI);
        let mut machine = fixture.machine();
        machine.jobs.insert(
            "pi".into(),
            JobView {
                kind: JobKind::Install,
                running: true,
                doing: "fetching @earendil-works/pi-coding-agent".into(),
                log: "added 41 packages".into(),
                error: String::new(),
            },
        );

        let pi = row(&rows(&machine, &[builtin()]), "pi").clone();
        assert_eq!(pi.state, State::Installing);
        assert_eq!(pi.need, "installing — fetching @earendil-works/pi-coding-agent");
        assert_eq!(pi.log, "added 41 packages");
        assert!(!pi.can_install, "one at a time");
    }

    #[test]
    fn an_install_that_failed_says_so_instead_of_going_quiet() {
        let fixture = Fixture::new("install-failed");
        fixture.harness("pi", PI);
        let mut machine = fixture.machine();
        machine.jobs.insert(
            "pi".into(),
            JobView {
                kind: JobKind::Install,
                running: false,
                doing: "fetching @earendil-works/pi-coding-agent".into(),
                log: "npm ERR! 404 Not Found".into(),
                error: "npm install exited 1".into(),
            },
        );

        let pi = row(&rows(&machine, &[builtin()]), "pi").clone();
        assert_eq!(pi.state, State::NotInstalled);
        assert!(pi.need.starts_with("npm install exited 1"), "{}", pi.need);
        assert!(pi.log.contains("404"));
        assert!(pi.can_install, "and it can be tried again");
    }

    #[test]
    fn a_harness_with_no_install_command_is_named_rather_than_offered() {
        // OpenClaw. Its own documentation is the only thing that knows how to install it, so
        // the row says what is missing and points at the README instead of running a guess.
        let fixture = Fixture::new("no-install");
        fixture.harness(
            "openclaw",
            "id: openclaw\nname: OpenClaw\ndocs: README.md\nunit: yantrik-openclaw.service\n\
             requires:\n  - binary: openclaw\n    why: install it from its own documentation\n",
        );
        let claw = row(&rows(&fixture.machine(), &[builtin()]), "openclaw").clone();
        assert_eq!(claw.state, State::NotInstalled);
        assert!(!claw.can_install);
        assert!(claw.docs.ends_with("openclaw/README.md"), "{}", claw.docs);
    }

    const HERMES: &str = "id: hermes\nname: Hermes\nrequires:\n  - binary: hermes\n    why: Hermes itself\n\
                          install:\n  command: sh {dir}/../lib/install/hermes.sh {dir}\n  doing: installing Hermes\n";

    #[test]
    fn hermes_is_marked_default_in_words_and_no_other_mind_is() {
        let fixture = Fixture::new("default-mark");
        fixture.harness("hermes", HERMES);
        fixture.harness("pi", PI);
        let rows = rows(&fixture.machine(), &[builtin()]);
        assert!(row(&rows, "hermes").default);
        assert!(!row(&rows, "pi").default && !row(&rows, "companion").default);
        let settings = include_str!("../../yantrik-ui-slint/ui/settings.slint");
        assert!(settings.contains("if h.is-default : Rectangle"), "the mark is drawn on the row");
        assert!(settings.contains("text: \"Default\";"), "and it is a word, not only a colour");
    }

    /// #2039: the row that says "Default" is the one `default_mind` names, and only that one.
    #[test]
    fn the_default_mark_stands_on_the_mind_the_machine_names() {
        let fixture = Fixture::new("default-mark-mind");
        fixture.harness("hermes", HERMES);
        fixture.harness("mind", MIND);
        let machine = Machine { default_mind: "mind", mind_installed: true, ..fixture.machine() };
        let marked = rows(&machine, &[builtin()]);
        assert!(row(&marked, "mind").default);
        assert!(!row(&marked, "hermes").default && !row(&marked, "companion").default);
        let none = rows(&Machine { default_mind: "", ..fixture.machine() }, &[builtin()]);
        assert!(none.iter().all(|r| !r.default), "an empty name marks no row");
    }

    #[test]
    fn the_mind_installing_as_the_default_says_it_takes_seconds_and_names_no_download() {
        let fixture = Fixture::new("default-installing-mind");
        fixture.harness("mind", MIND);
        let mut machine = Machine { default_mind: "mind", mind_installed: true, ..fixture.machine() };
        machine.jobs.insert("mind".into(), JobView { running: true, doing: "starting Yantrik Mind".into(), ..Default::default() });
        let mind = row(&rows(&machine, &[builtin()]), "mind").clone();
        assert_eq!(mind.state, State::Installing);
        assert_eq!(mind.need, crate::default_mind::MIND_SAYS.setting_up);
        assert!(!mind.need.contains("internet") && !mind.need.contains("GB"), "{}", mind.need);
    }

    #[test]
    fn the_default_mind_installing_says_how_long_and_what_it_needs() {
        let fixture = Fixture::new("default-installing");
        fixture.harness("hermes", HERMES);
        let mut machine = fixture.machine();
        machine.jobs.insert("hermes".into(), JobView { running: true, doing: "installing Hermes".into(), ..Default::default() });
        let hermes = row(&rows(&machine, &[builtin()]), "hermes").clone();
        assert_eq!(hermes.state, State::Installing);
        assert_eq!(hermes.need, "Setting up Hermes, your mind, about 4 minutes. It needs the internet.");
    }

    #[test]
    fn an_install_that_said_why_it_did_not_happen_offers_install_again() {
        let fixture = Fixture::new("install-again");
        fixture.harness("hermes", HERMES);
        let fresh = row(&rows(&fixture.machine(), &[builtin()]), "hermes").clone();
        assert_eq!(fresh.install_label, "Install");
        let mut machine = fixture.machine();
        machine.jobs.insert("hermes".into(), JobView { error: crate::default_mind::NO_INTERNET.into(), ..Default::default() });
        let refused = row(&rows(&machine, &[builtin()]), "hermes").clone();
        assert!(refused.can_install);
        assert_eq!(refused.install_label, "Install again");
        assert!(refused.need.starts_with(crate::default_mind::NO_INTERNET), "{}", refused.need);
    }

    const MIND: &str = "id: mind\nname: Yantrik Mind\nrequires:\n  - file: /opt/yantrik-mind/bin/yantrik-mind\n    why: the Mind itself\n\
                        install:\n  command: sh {dir}/../lib/install/mind.sh\n";

    #[test]
    fn choose_here_bundled_mind_is_selectable_after_its_old_install_stamp_disappears() {
        let fixture = Fixture::new("off-mind");
        fixture.harness("mind", "id: mind\nname: Yantrik Mind\nunit: yantrik-mind.service\nsystem: true\nrequires:\n  - file: ~/.local/state/yantrik/harnesses/mind/installed\n");
        let machine = Machine { mind_installed: true, ..fixture.machine() };
        let stopped = row(&rows(&machine, &[builtin()]), "mind").clone();
        assert_eq!(stopped.state, State::Ready);
        assert!(!stopped.need.contains('/') && stopped.need.contains("Starts when you choose it"));
    }

    #[test]
    fn with_no_mind_installed_settings_names_no_mind_that_is_not_there() {
        let fixture = Fixture::new("no-mind");
        fixture.harness("mind", MIND);
        fixture.harness("hermes", HERMES);
        let rows = rows(&fixture.machine(), &[builtin()]);
        assert!(rows.iter().all(|r| r.id != "mind" && !r.name.contains("Yantrik Mind")), "{rows:?}");
        assert!(rows.iter().any(|r| r.id == "hermes"));
    }

    #[test]
    fn the_mind_is_a_row_once_it_is_installed_or_attached() {
        let fixture = Fixture::new("with-mind");
        fixture.harness("mind", MIND);
        let mut machine = fixture.machine();
        machine.mind_installed = true;
        assert!(rows(&machine, &[builtin()]).iter().any(|r| r.id == "mind"));
        let attached = rows(&fixture.machine(), &[builtin(), entry("mind", false)]);
        assert_eq!(row(&attached, "mind").state, State::Attached, "attached wins, as everywhere else");
    }

    #[test]
    fn a_harness_with_no_unit_never_offers_to_start_one() {
        // Hermes lives inside its own gateway. `systemctl --user enable yantrik-hermes` would
        // fail with a sentence about a unit that was never meant to exist.
        let fixture = Fixture::new("no-unit");
        fixture.harness("hermes", "id: hermes\nname: Hermes\n");
        let hermes = row(&rows(&fixture.machine(), &[builtin()]), "hermes").clone();
        assert_eq!(hermes.state, State::Ready);
        assert!(!hermes.can_start);
        assert!(hermes.need.contains("its own service"), "{}", hermes.need);
    }

    #[test]
    fn no_row_can_carry_what_is_in_a_config_file() {
        // The rule the issue states outright: a row names the file and the variable, nothing
        // else. Nothing here opens a config, and this is the test that keeps it that way.
        let fixture = Fixture::new("no-keys");
        let dir = fixture.harness("pi", PI);
        std::fs::write(dir.join("yantrik_pi.py"), "# harness\n").unwrap();
        fixture.program("pi");
        fixture.config("pi.json", r#"{"api_key": "sk-do-not-print-me-0001"}"#);

        for row in rows(&fixture.machine(), &[builtin(), entry("pi", true)]) {
            let everything = format!(
                "{} {} {} {} {} {}",
                row.name, row.detail, row.need, row.log, row.docs, row.unit
            );
            assert!(!everything.contains("sk-do-not-print-me"), "a row carried a key: {everything}");
        }
    }

    #[test]
    fn the_builtin_comes_first_and_strays_come_last() {
        let fixture = Fixture::new("order");
        fixture.harness("pi", PI);
        fixture.harness("deepseek", "id: deepseek\nname: DeepSeek\n");
        let rows = rows(&fixture.machine(), &[builtin(), entry("mind", false)]);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["companion", "deepseek", "pi", "mind"]);
        assert!(rows[0].builtin);
        assert_eq!(rows[3].state, State::Attached, "an attached mind with no manifest is just here");
    }

    #[test]
    fn a_directory_with_no_manifest_is_not_a_harness() {
        // `lib` is shared Python and `tests` is a test suite. Neither is a mind.
        let fixture = Fixture::new("no-manifest");
        std::fs::create_dir_all(fixture.share().join("lib")).unwrap();
        std::fs::write(fixture.share().join("lib/yantrik_harness.py"), "# shared\n").unwrap();
        fixture.harness("pi", PI);
        let rows = rows(&fixture.machine(), &[builtin()]);
        assert_eq!(rows.len(), 2, "{:?}", rows.iter().map(|r| &r.id).collect::<Vec<_>>());
    }

    #[test]
    fn a_broken_manifest_costs_one_row_and_not_the_page() {
        let fixture = Fixture::new("broken");
        fixture.harness("pi", PI);
        fixture.harness("wat", "id: [this is not a string\n");
        fixture.harness("noid", "name: Nameless\n");
        let rows = rows(&fixture.machine(), &[builtin()]);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["companion", "pi"]);
    }

    #[test]
    fn the_first_root_that_has_an_id_wins() {
        // A checkout shadowing the image, which is how this gets developed.
        let fixture = Fixture::new("shadow");
        fixture.harness("pi", PI);
        let other = fixture.root.join("checkout");
        std::fs::create_dir_all(other.join("pi")).unwrap();
        std::fs::write(other.join("pi").join(MANIFEST), "id: pi\nname: Pi from a checkout\n")
            .unwrap();

        let manifests = read_manifests(&[other.clone(), fixture.share()]);
        assert_eq!(manifests["pi"].name, "Pi from a checkout");
        let manifests = read_manifests(&[fixture.share(), other]);
        assert_eq!(manifests["pi"].name, "Pi");
    }

    #[test]
    fn a_path_a_row_shows_is_one_a_person_can_read() {
        // Hermes's documentation is two directories above its own, and
        // `/opt/yantrik/share/harnesses/hermes/../../docs/harness.md` on a settings card is a
        // path nobody reads at a glance.
        let home = Path::new("/home/someone");
        assert_eq!(
            display_path(Path::new("/opt/yantrik/share/harnesses/hermes/../../docs/harness.md"), home),
            "/opt/yantrik/share/docs/harness.md"
        );
        assert_eq!(
            display_path(Path::new("/home/someone/.config/yantrik/pi.json"), home),
            "~/.config/yantrik/pi.json"
        );
        // Cleaned lexically, so a `..` that cannot be cancelled is left where it is rather than
        // quietly changing which directory the path names.
        assert_eq!(display_path(Path::new("../../elsewhere"), home), "../../elsewhere");
    }

    #[test]
    fn dir_in_an_install_command_becomes_where_the_manifest_was_found() {
        let fixture = Fixture::new("dir-substitution");
        let dir = fixture.harness(
            "hermes",
            "id: hermes\ninstall:\n  command: cp -r {dir}/. ~/.hermes/plugins/yantrik/\n",
        );
        let manifests = read_manifests(&[fixture.share()]);
        let install = manifests["hermes"].install.clone().unwrap();
        assert_eq!(
            install.command_in(&manifests["hermes"].dir),
            format!("cp -r '{}'/. ~/.hermes/plugins/yantrik/", dir.display())
        );
    }

    #[test]
    fn a_directory_name_with_shell_syntax_in_it_stays_a_name() {
        // `{dir}` used to go in raw, inside the manifest's own double quotes, so a directory
        // called `x";touch pwned;"` was a second command run as the person.
        let install = Install { command: "sh {dir}/install.sh".into(), doing: String::new() };
        let odd = Path::new("/tmp/it's $(here) `too`\"x");
        let command = install.command_in(odd);
        assert_eq!(command, r#"sh '/tmp/it'\''s $(here) `too`"x'/install.sh"#);
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("printf %s {}", command.trim_start_matches("sh ").trim_end_matches("/install.sh"))])
            .output();
        if let Ok(out) = out {
            assert_eq!(String::from_utf8_lossy(&out.stdout), odd.display().to_string());
        }
    }

    #[test]
    fn every_manifest_this_repo_ships_parses_and_says_enough_to_act_on() {
        // The manifests are data, and data in a repository rots quietly. This reads the real
        // ones from the checkout rather than a fixture.
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
        if !repo.exists() {
            return; // built somewhere the sources are not, which is fine
        }
        let manifests = read_manifests(&[repo]);
        for id in ["hermes", "pi", "deepseek", "openclaw"] {
            let manifest = manifests
                .get(id)
                .unwrap_or_else(|| panic!("harnesses/{id} has no {MANIFEST}"));
            assert!(!manifest.name.is_empty(), "{id} has no name");
            assert!(!manifest.docs.is_empty(), "{id} points at no documentation");
            assert!(!manifest.requires.is_empty(), "{id} claims to need nothing at all");
            for need in manifest.requires.iter().chain(&manifest.setup) {
                let named = [&need.binary, &need.file, &need.config]
                    .iter()
                    .filter(|f| !f.is_empty())
                    .count();
                assert_eq!(named, 1, "{id}: a need names exactly one of binary/file/config");
                assert!(!need.why.trim().is_empty(), "{id}: a need with no `why` is a dead end");
            }
        }
        // The one that has to be startable from the page, because it is the one that was found
        // dead on the machine.
        assert_eq!(manifests["pi"].unit, "yantrik-pi.service");
        assert_eq!(manifests["deepseek"].unit, "yantrik-deepseek.service");
        assert!(manifests["hermes"].unit.is_empty(), "Hermes is started by Hermes");
    }

    /// The Install button is only as good as the command behind it, and every one of them ran
    /// straight into "command not found" on a fresh image: Hermes's needed `hermes`, Pi's needed
    /// `npm`, and the image ships neither. So every harness that can be missing its own program
    /// installs it through a script in harnesses/lib/install, which fetches what the image lacks —
    /// and that script has to be one that exists.
    #[test]
    fn every_install_button_runs_a_script_that_ships_and_brings_its_own_program() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
        if !repo.exists() {
            return;
        }
        let manifests = read_manifests(&[repo]);
        for id in ["hermes", "pi", "openclaw"] {
            let manifest = &manifests[id];
            let install = manifest
                .install
                .as_ref()
                .unwrap_or_else(|| panic!("{id} is missing its own program and has no Install"));
            let command = install.command_in(&manifest.dir);
            let script = command
                .split_whitespace()
                .map(|w| w.replace('\'', ""))
                .find(|w| w.ends_with(".sh"))
                .unwrap_or_else(|| panic!("{id}: `{command}` runs no installer script"));
            assert!(Path::new(&script).is_file(), "{id}: {script} does not exist");
            assert!(script.contains("lib/install/"), "{id}: installers live in harnesses/lib/install");
        }
    }

    #[test]
    fn the_per_user_bin_is_looked_in_even_when_path_does_not_name_it() {
        let home = Path::new("/home/ada");
        let dirs = crate::programs::search_dirs("/usr/bin:/bin", home);
        assert_eq!(dirs.last(), Some(&user_bin_dir(home)), "a session PATH lacks it");
        let named = crate::programs::search_dirs("/home/ada/.local/bin:/usr/bin", home);
        assert_eq!(named.iter().filter(|d| **d == user_bin_dir(home)).count(), 1);
        assert_eq!(crate::programs::search_dirs(":/usr/bin", Path::new("")), vec![PathBuf::from("/usr/bin")]);
    }

    /// The timer reader's path with an injected clock: the kept table, and a reload (run inline
    /// here, on a worker in `manifests()`) only when one is due.
    fn cached(table: &ManifestTable, now: std::time::Instant) -> std::sync::Arc<HashMap<String, Manifest>> {
        match table.peek(now) {
            (None, claim) => {
                let _clear = claim.then(|| ReloadGuard(&table.reloading));
                table.fresh(now)
            }
            (Some(kept), true) => {
                let _clear = ReloadGuard(&table.reloading);
                table.fresh(now);
                kept
            }
            (Some(kept), false) => kept,
        }
    }

    #[test]
    fn the_table_reads_the_manifests_once_until_one_changes() {
        let fixture = Fixture::new("table");
        let dir = fixture.harness("hermes", "id: hermes\nrequest_tokens: 12000\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        assert_eq!(cached(&table, t0)["hermes"].request_tokens, 12_000);
        // A thousand asks inside the window, and past it with nothing changed: no second read.
        for i in 0..1000 {
            cached(&table, t0 + std::time::Duration::from_millis(i));
        }
        cached(&table, t0 + RELOAD_WINDOW * 3);
        assert_eq!(table.loads(), 1, "an unchanged manifest is not read again");

        // An edit is invisible to a timer reader inside the window and seen after it.
        let file = dir.join(MANIFEST);
        std::fs::write(&file, "id: hermes\nrequest_tokens: 5000\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        let inside = t0 + RELOAD_WINDOW * 3 + std::time::Duration::from_secs(1);
        assert_eq!(cached(&table, inside)["hermes"].request_tokens, 12_000, "still inside the window");
        // The reload that runs past the window is for the NEXT reader: the caller keeps what it had.
        cached(&table, t0 + RELOAD_WINDOW * 4);
        assert_eq!(cached(&table, t0 + RELOAD_WINDOW * 4)["hermes"].request_tokens, 5_000, "the changed manifest is read after the window");
        assert_eq!(table.loads(), 2);
    }

    #[test]
    fn a_decision_reads_the_disk_as_it_is_now_whatever_the_window() {
        let fixture = Fixture::new("table-fresh");
        fixture.harness("pi", "id: pi\nunit: yantrik-pi.service\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        assert_eq!(table.fresh(t0).len(), 1);
        // Installed a moment later, inside the window: the timer reader does not see it, and the
        // freeze (which asks `fresh`) does.
        fixture.harness("mind", "id: mind\nunit: yantrik-mind.service\n");
        assert_eq!(cached(&table, t0 + std::time::Duration::from_secs(1)).len(), 1);
        let units: Vec<String> = table.fresh(t0 + std::time::Duration::from_secs(1)).values().map(|m| m.unit.clone()).collect();
        assert!(units.contains(&"yantrik-mind.service".to_string()), "{units:?}");
        assert_eq!(table.loads(), 2);
        // A sweep that finds nothing changed parses nothing.
        table.fresh(t0 + std::time::Duration::from_secs(2));
        assert_eq!(table.loads(), 2);
    }

    #[test]
    fn a_manifest_rewritten_after_the_table_was_read_is_the_one_a_job_gets() {
        let fixture = Fixture::new("table-job");
        let dir = fixture.harness("pi", "id: pi\nunit: yantrik-pi.service\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        assert_eq!(table.fresh(t0)["pi"].unit, "yantrik-pi.service");
        // `yos` upgrades it a moment later (a new length, so the sweep sees it on any clock).
        std::fs::write(dir.join(MANIFEST), "id: pi\nunit: yantrik-pi-next.service\n").unwrap();
        let soon = t0 + std::time::Duration::from_secs(1);
        assert_eq!(cached(&table, soon)["pi"].unit, "yantrik-pi.service", "the Settings list may be a window behind");
        // The Install or Start button reads `manifests_fresh` = `fresh`: the job runs the new one.
        assert_eq!(table.fresh(soon)["pi"].unit, "yantrik-pi-next.service");
    }

    #[test]
    fn invalidate_makes_the_next_read_load_again() {
        let fixture = Fixture::new("table-invalidate");
        fixture.harness("pi", "id: pi\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        table.fresh(t0);
        table.invalidate();
        let (_, due) = table.peek(t0 + std::time::Duration::from_millis(1));
        assert!(due, "an invalidated table is due at once, inside the window");
        table.fresh(t0);
        assert_eq!(table.loads(), 2);
    }

    #[test]
    fn a_reload_is_claimed_by_one_thread() {
        let fixture = Fixture::new("table-claim");
        fixture.harness("pi", "id: pi\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        table.fresh(t0);
        let later = t0 + RELOAD_WINDOW;
        assert!(table.peek(later).1, "the first to ask claims it");
        assert!(!table.peek(later).1, "the second takes the kept table and does not reload");
    }
    #[test]
    fn a_manifest_rewritten_in_the_same_timestamp_is_seen_by_its_length() {
        let fixture = Fixture::new("table-len");
        let dir = fixture.harness("hermes", "id: hermes\nrequest_tokens: 9\n");
        let file = dir.join(MANIFEST);
        let same = std::time::SystemTime::now() - std::time::Duration::from_secs(100);
        let stamp_it = |file: &Path| std::fs::File::options().write(true).open(file).unwrap().set_modified(same).unwrap();
        stamp_it(&file);
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        assert_eq!(table.fresh(t0)["hermes"].request_tokens, 9);
        // Another length, the very same modification time (a coarse clock, a drvfs mount).
        std::fs::write(&file, "id: hermes\nrequest_tokens: 12000\n").unwrap();
        stamp_it(&file);
        assert_eq!(table.fresh(t0)["hermes"].request_tokens, 12_000);
        assert_eq!(table.loads(), 2);
    }

    #[test]
    fn the_reload_flag_clears_when_a_reload_panics() {
        let flag = std::sync::atomic::AtomicBool::new(true);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _clear = ReloadGuard(&flag);
            panic!("a manifest parse that panicked");
        }));
        assert!(!flag.load(std::sync::atomic::Ordering::Acquire), "the table can reload again");
    }

    #[test]
    fn an_older_sweep_never_replaces_a_newer_table() {
        let fixture = Fixture::new("table-ticket");
        fixture.harness("pi", "id: pi\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        // The slow reload took its ticket before the fast one, and stores after it.
        let slow = table.tickets.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        fixture.harness("mind", "id: mind\n");
        assert_eq!(table.fresh(t0).len(), 2, "the later sweep stores");
        let state = table.lock();
        assert!(slow < state.ticket, "the earlier ticket is older than the stored one");
        drop(state);
        assert_eq!(table.fresh(t0).len(), 2);
    }

    #[test]
    fn a_manifest_added_after_the_first_load_is_found_after_the_window() {
        let fixture = Fixture::new("table-added");
        fixture.harness("pi", "id: pi\n");
        let table = ManifestTable::new(vec![fixture.share()]);
        let t0 = std::time::Instant::now();
        assert_eq!(cached(&table, t0).len(), 1);
        fixture.harness("mind", "id: mind\n");
        cached(&table, t0 + RELOAD_WINDOW);
        assert_eq!(cached(&table, t0 + RELOAD_WINDOW).len(), 2);
    }
}
