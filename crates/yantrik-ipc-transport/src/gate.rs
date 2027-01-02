//! The one rule every `app.act` meets, whoever answers it: the machine's ceiling, the person's
//! mode, and the grant that stands in for their Allow.
//!
//! # Why it is here
//!
//! This lived in `yantrik-app-runtime::control`, where `Registry::act` enforced it for every app
//! window — the one function every `app.act` to a window crosses, whoever sent it (#116, #49).
//! Three services do not cross it. System Monitor, Notifications and Weather answer `app.act` in
//! their own `ServiceHandler` and dispatched the action straight away, so `kill_process` — graded
//! `dangerous` in the service's own surface — ran on any call to its socket: no ceiling, no mode,
//! no grant (#153). `yos act system-monitor kill_process pid=…` with the window closed falls
//! through to the service, and so did a raw JSON-RPC line.
//!
//! A service must not link Slint to be told no, and the check is not pure data either: a grant is
//! spent by a call to the shell. So it lives beside [`SyncRpcClient`], for the reason
//! [`crate::service`] does, and `yantrik_app_runtime::control` re-exports it unchanged. A window
//! and a service now refuse with one function and in the same words.
//!
//! # The order
//!
//! 1. **The ceiling** (`tool_permission` in `settings.yaml`), on the grade alone. Nothing reaches
//!    past it: not a mode, not a grant. `CEILING:`.
//! 2. **The grant**, if the call carries one, spent through the shell — and only once the ceiling
//!    has passed. Spent first, a person's Allow was used up on an act that was then refused for
//!    being above the ceiling, and never ran (#154).
//! 3. **The mode** (`mind-mode.json`, beside the settings): above what it runs unasked, with no
//!    grant spent and no session rule for the action, the call is refused with `GRANT:` and told
//!    how to get one. So is an action whose own published description says it cannot be undone
//!    ([`unrecoverable`]), in every mode but full bypass (`bypass_all`) and whatever its grade
//!    above `safe` — plain bypass included, since 28 September 2026: the shell's table and the
//!    MCP bridge already asked about those, and until this rule moved here
//!    `yos act` or a raw socket ran `calendar.delete_event` in auto with nobody asked (map gap 4
//!    of the surface SDK). A session rule never covers one, and in plan mode no session rule
//!    covers anything — plan raises no card, so there is no standing answer to one. The
//!    administrator's standing rules (`standing_rules` in the same file, 15 October 2026) answer
//!    as a session rule does, and only in auto or a bypass and never for a `dangerous` action
//!    ([`Mode::standing_covers`]).
//!
//! The whole table is generated into `deploy/yantrik-os/surface-vectors.json` by this module's
//! tests, and every other implementation of it replays that file.
//!
//! [`permit`] is all three, for a caller that holds the grade where it holds the call — a
//! service. A window cannot: its grades live on the UI thread and file and socket IO does not
//! belong there, so its RPC thread spends the grant with [`Authority::spend`] and its UI thread
//! decides with [`decide`]. Same steps, same order, same sentences.
//!
//! `describe` never comes here. Reading an app is free.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use yantrik_ipc_contracts::action_kind::ActionKind;

use crate::{always_asked::always_asked, reach::Origin, SyncRpcClient};

// ── The ceiling ─────────────────────────────────────────────────────

/// The grades an action can carry, lowest first. The same ladder the MCP bridge and the
/// companion's `parse_permission` use; held as strings because an `Action`'s own `permission` is
/// a `&'static str`.
pub const LADDER: [&str; 4] = ["safe", "standard", "sensitive", "dangerous"];

/// Where a grade sits on [`LADDER`], or `None` if it is not a level this OS defines.
pub fn grade(permission: &str) -> Option<usize> {
    LADDER.iter().position(|g| *g == permission)
}

/// Whether a caller capped at `cap` may use an action graded `graded` — the ceiling's comparison
/// alone, for a caller that holds a cap of its own rather than the machine's. The companion's
/// `app_action` asks this against `tools.max_permission` before it sends anything, so the ladder
/// it reads is this one and not a copy.
///
/// `None` when `graded` is not a level this OS defines: that is refused, never waved through. A
/// cap off the ladder reads as [`DEFAULT_CEILING`], as the machine's does.
pub fn permits(cap: &str, graded: &str) -> Option<bool> {
    let level = grade(graded)?;
    let cap = grade(cap).unwrap_or_else(|| grade(DEFAULT_CEILING).unwrap());
    Some(level <= cap)
}

// ── What cannot be undone ───────────────────────────────────────────

/// The wording that makes an action's own description a promise that it cannot be taken back.
///
/// Lowercased, matched as substrings. The same seven, in the same order, the shell's
/// `approvals::unrecoverable` used (it now asks this function) and the MCP bridge's
/// `UNRECOVERABLE_PHRASES` carries; `surface-vectors.json` publishes the list so a port can check
/// its own copy phrase for phrase.
pub const UNRECOVERABLE_PHRASES: [&str; 7] = [
    "not recoverable",
    "cannot be undone",
    "can't be undone",
    "irreversible",
    "permanently",
    "permanent",
    "no undo",
];

/// Does the app's own sentence about an action say it cannot be taken back?
///
/// The grade ladder has no rung for "recoverable", and `calendar.delete_event` — graded
/// `sensitive`, published as "It is not recoverable" — is the action that showed it matters: the
/// mode menu promises auto still asks about the destructive ones. So the sentence decides too, in
/// [`decide`], on every door. One reading of the sentence for the whole machine: the shell's card
/// draws its red warning line from this, and refuses to mint a session rule on the strength of it.
pub fn unrecoverable(purpose: &str) -> bool {
    let lower = purpose.to_lowercase();
    UNRECOVERABLE_PHRASES.iter().any(|phrase| lower.contains(phrase))
}

// ── What runs whatever it is given ──────────────────────────────────

pub use yantrik_ipc_contracts::control_surface::{
    always_asks, fetches_address, leaves_machine, ALWAYS_ASKS, LEAVES_MACHINE, OPEN_ENDED,
};

/// Does the app's own description declare that the action runs whatever it is given — a command
/// line, a script, keystrokes into a shell — so it can do anything the person can?
///
/// Declared, not guessed: an app says it with `Action::open_ended()`, which puts [`OPEN_ENDED`]
/// at the end of the description, and this looks for that one sentence (case aside). What it
/// decides, in [`decide`]: above `safe` it asks in `ask` and `auto`, and — unlike
/// what [`unrecoverable`] reads — a session rule covers it, so a mind asks once per session to
/// run commands rather than once per command. When an action says both, cannot-be-undone wins:
/// it asks every time and no rule answers it.
pub fn open_ended(purpose: &str) -> bool {
    purpose.to_lowercase().contains(&OPEN_ENDED.to_lowercase())
}

/// The ceiling used when `settings.yaml` is missing, unreadable, or says nothing usable —
/// the same default the shell's own `UserSettings` carries, so a machine that has never
/// opened Settings behaves the way Settings would show it.
pub const DEFAULT_CEILING: &str = "sensitive";

/// Path of the shell's settings file. The ceiling is read from it here, and the theme from it in
/// `yantrik_app_runtime::theme`, which asks this function so the two cannot name different files.
pub fn settings_path() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/yantrik/settings.yaml")
}

/// The machine's ceiling for programmatic callers, from the shell's settings file.
///
/// Read per call rather than cached at startup: the whole point of the setting is that a
/// person can tighten it while apps are running, and a boundary that only notices at launch
/// is a boundary the Settings screen lies about. The file is a few hundred bytes and an
/// `act` happens at human-or-model speed, so the read costs nothing that matters.
pub fn configured_ceiling() -> String {
    let Ok(text) = std::fs::read_to_string(settings_path()) else {
        return DEFAULT_CEILING.to_string();
    };
    ceiling_from(&text)
}

/// Pull `tool_permission` out of settings text. Only that key is parsed, for the same reason
/// the theme only parses its two: the rest of the file is the shell's business.
pub fn ceiling_from(text: &str) -> String {
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        if key.trim() != "tool_permission" {
            continue;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if grade(value).is_some() {
            return value.to_string();
        }
        tracing::warn!(kind = DEFAULT_CEILING, "tool_permission is not a grade; using the default");
        return DEFAULT_CEILING.to_string();
    }
    DEFAULT_CEILING.to_string()
}

// ── The mode, and the grant that stands in for it ───────────────────
//
// The ceiling is the machine's wall. Under it the PERSON has a mode — plan, ask, auto, bypass or
// full bypass (`bypass_all`) — that says what a caller may do without being asked, and for a while the mode lived only in
// the shell and the MCP bridge: the bridge read it off `describe shell`, raised a card when the
// mode said to, and ran the action once the person had pressed Allow. Nothing else did. `yos
// act` and a raw JSON-RPC client on the socket ran a `sensitive` action in `ask` mode with no
// card and no record (issues #49 and #116).
//
// So the mode is read here too, the way the ceiling is: the shell writes it to a small file
// beside `settings.yaml` whenever it changes (`mind_mode::publish_policy_file` in the shell), and
// every dispatch reads it per call. The file also names the shell that wrote it — its pid, the
// start time the kernel gives that pid, and the boot the machine was in — and a file whose shell
// is not running reads as `ask`: a shell that died in bypass, or with "allow for this session"
// rules, must not keep either in force until the next shell start happens to rewrite the file
// (#154). The boot id is the part a reboot cannot leave standing: the file itself survives one
// on disk, and in theory the kernel could hand a new process the same pid at the same start
// tick, so without it the old shell's name could still match (#333).
//
// A call above what the mode allows must carry a GRANT — the
// `request_id` the shell's `request_approval` minted and a person's Allow turned into one — and
// the dispatch spends it through the shell's `consume_approval` before the handler runs. The
// bridge and `yos act` ask for the card on the caller's behalf; a raw client can do the same
// three steps itself. Whichever door a call came through, it meets the same question.
//
// What an app learns from all of this is one bit: a grant was, or was not, attached and spent.
// The card, the countdown and the store are the shell's.

/// The file the shell publishes the mode in, beside the settings file.
pub const MODE_FILE: &str = "mind-mode.json";

/// The modes a desktop can be in, strictest first, and what each runs without asking: the
/// highest grade on [`LADDER`] a caller may use with no grant. One column of the table in the
/// shell's `mind_mode::Modes::decide` and the bridge's `decide`, which stay the definition.
///
/// The two bypasses share a column: both run every grade under the ceiling unasked. What tells
/// them apart is not a grade but the app's own word that an action cannot be undone
/// ([`unrecoverable`]) — a purchase, a calendar delete. Bypass still asks about those, as every
/// stricter mode does; full bypass (`bypass_all`) is the one mode that does not
/// ([`Mode::asks_before_what_cannot_be_undone`]).
pub const MODES: [(&str, &str); 4] = [
    ("plan", "safe"),
    ("ask", "standard"),
    ("auto", "sensitive"),
    ("bypass_all", "dangerous"),
];

/// The name the shell's file and socket give Bypass: the mode that asks nothing (#1687). The old
/// `bypass`, which still asked before what cannot be undone, is Auto now; an older shell's file
/// that says it is read as `auto` ([`mode_from`]), which is never looser than what it meant.
pub const BYPASS: &str = "bypass_all";

/// The modes a person enters for a while and that end on their own — 15 minutes, an hour, or
/// until the shell restarts — never written down for the next session. The file carries when
/// one ends, and [`mode_from`] honours that.
pub const TIME_BOXED: [&str; 1] = [BYPASS];

/// Whether `name` is one of the [`TIME_BOXED`] modes: Bypass.
pub fn is_bypass(name: &str) -> bool {
    TIME_BOXED.contains(&name)
}

/// What the dispatch runs without a grant in every mode, plan included.
///
/// Plan mode's own column says `safe`, and the bridge enforces that for a mind on it. The
/// dispatch cannot: the desktop's own processes call `standard` actions on these sockets to work
/// at all — every app's notifications and Calendar's and Email's services are started on demand
/// through the shell's `start_service`, and a second launch of an editor hands its file to the
/// open window with `open` — and nothing here can tell those callers from a mind until the
/// socket carries identity (#43). Refusing them would stop the person's own desktop working the
/// moment they chose plan for the mind. Everything above this still needs a grant in plan, and
/// the shell mints none there.
pub const SOCKET_FLOOR: &str = "standard";

/// The mode assumed when the shell has published nothing usable: `ask`, the strictest mode that
/// still lets ordinary work happen and the one the shell itself boots into. A missing file is not
/// a permission, so this fails closed, exactly as the bridge does when `describe shell` says
/// nothing about the mode.
pub const DEFAULT_MODE: &str = "ask";

/// Where the shell publishes the mode.
pub fn mode_path() -> PathBuf {
    settings_path().with_file_name(MODE_FILE)
}

/// What [`Mode::agent`] holds for a caller that presented an agent token the shell could not name.
/// No agent id looks like it, so no session rule is keyed to it, and [`Mode::covers`] refuses it.
pub const UNVERIFIED_AGENT: &str = "?unverified";

/// The mode as the shell last published it: its name, and the session rules beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mode {
    pub name: String,
    /// `(app, action, agent)` triples a person allowed for the rest of the session from the card's
    /// "Allow for this session". A rule covers any arguments, but only its own action, and only
    /// for the agent it was given to.
    pub session_rules: Vec<(String, String, String)>,
    /// The agent this call arrived as (`pi:c-7f3a91`), from the token's reach, or empty for a
    /// caller that runs as no agent. A session rule covers the one agent it was given to
    /// (#1687); set by [`Authority::held_by`], and empty until it is.
    pub agent: String,
    /// `(app, action)` pairs this machine's ADMINISTRATOR allows from the shell's start, written
    /// by root into `/etc/yantrik/standing-rules.conf` and published by the shell beside the
    /// session rules (Pranab's decision of 15 October 2026, for unattended machines). They answer
    /// what a session rule answers and less: only in auto and either bypass, never an action
    /// graded `dangerous`, never one that cannot be undone ([`Mode::standing_covers`]). The shell
    /// publishes only the ones in force; the limits are held here as well, so a file that says
    /// more than the shell would have is not believed.
    pub standing_rules: Vec<(String, String)>,
}

impl Mode {
    pub fn named(name: &str) -> Mode {
        Mode { name: name.to_string(), session_rules: Vec::new(), agent: String::new(), standing_rules: Vec::new() }
    }

    /// The highest grade this mode runs unasked, as a position on [`LADDER`]. A name that is
    /// not a mode reads as `ask`, never as something looser.
    pub fn allows(&self) -> usize {
        MODES
            .iter()
            .find(|(name, _)| *name == self.name)
            .and_then(|(_, top)| grade(top))
            .unwrap_or_else(|| grade("standard").unwrap())
    }

    /// Whether this mode asks about an action whose own description says it cannot be undone,
    /// whatever its grade above `safe`. Every mode does except full bypass: that is the whole of
    /// the difference between it and bypass, and the reason a person picks it on purpose. A name
    /// that is not a mode reads as `ask` here too, so it asks.
    pub fn asks_before_what_cannot_be_undone(&self) -> bool {
        self.name != "bypass_all"
    }

    /// Whether this mode asks about an action that runs whatever it is given ([`open_ended`])
    /// before it runs, whatever its grade above `safe`. The same modes as for what cannot be
    /// undone, but neither bypass (#1353): a bypass runs commands unasked and audited. A session
    /// rule answers this question where it is asked, and never that one.
    pub fn asks_before_open_ended(&self) -> bool {
        !is_bypass(&self.name)
    }

    /// Whether a session rule is the person's standing answer for `app.action`.
    pub fn covers(&self, app: &str, action: &str) -> bool {
        // A caller that presented a token the shell does not know has no agent to give a rule to;
        // a rule keyed `""` is the untokened caller's and never covers one that presented a token.
        self.agent != UNVERIFIED_AGENT && self.session_rules.iter().any(|(a, x, who)| a == app && x == action && *who == self.agent)
    }

    /// Whether one of the administrator's standing rules answers `app.action` at `level` on
    /// [`LADDER`]. Only in auto or a bypass — in ask and plan they answer nothing, so a person
    /// who lowers the mode gets the asks back — and never for a `dangerous` action: the card's
    /// "Allow for this session" is never offered for one, and a standing rule is that button
    /// pressed ahead of time. What cannot be undone is excluded by the caller, [`decide`], before
    /// this is asked, as it is for a session rule.
    pub fn standing_covers(&self, app: &str, action: &str, level: usize) -> bool {
        matches!(self.name.as_str(), "auto" | "bypass_all")
            && level < grade("dangerous").unwrap()
            && self.standing_rules.iter().any(|(a, x)| a == app && x == action)
    }
}

/// The mode right now, from the file the shell writes. Read per call for the reason the ceiling
/// is: a person changes the mode from the chip while apps are running, and a dispatch that read
/// it once at launch would be enforcing a mode the chip no longer shows.
pub fn configured_mode() -> Mode {
    let Ok(text) = std::fs::read_to_string(mode_path()) else {
        return Mode::named(DEFAULT_MODE);
    };
    mode_from(&text, unix_now())
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The start time of `pid` — field 22 of `/proc/<pid>/stat`, clock ticks since boot — or
/// `None` when there is no such process or no `/proc` to ask.
///
/// A pid on its own says nothing: the kernel reuses them, and a recycled pid would resurrect a
/// dead shell's mode. A pid and the start time it was recorded with name one process, because
/// whatever reuses the pid does not also reuse the boot tick it started at.
pub fn proc_start_ticks(pid: u32) -> Option<u64> {
    proc_stat(pid).map(|(_, start)| start)
}

/// `pid`'s state character (field 3 of `/proc/<pid>/stat`) and start time (field 22), or `None`
/// when there is no such process or no `/proc` to ask.
fn proc_stat(pid: u32) -> Option<(char, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 2, the command name, may hold spaces and parentheses — a shell called `(tmux)` is
    // one field — so the fields are counted from the LAST `)`, which closes it. The token after
    // that is field 3, the state, and starttime is field 22: index 19 from there.
    let after_comm = stat.rsplit_once(')')?.1;
    let mut fields = after_comm.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let start = fields.nth(18)?.parse().ok()?;
    Some((state, start))
}

/// The boot this machine is in — `/proc/sys/kernel/random/boot_id` — or `None` when there is no
/// `/proc` to ask. The kernel picks a fresh random id on every boot, so an identity recorded
/// under a different one names a machine that has since restarted (#333).
pub fn boot_id() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|id| !id.is_empty())
}

/// Whether the shell that wrote `doc` is the process still running under that pid, in this boot.
///
/// A file that names no shell — one an older shell wrote, or a program wrote by hand — reads as
/// it always did: anybody who can write this file can write any mode into it, so demanding an
/// identity from such a writer would close no door the same-uid limit leaves open (#154, item 5).
/// A file that DOES name one is trusted only while that shell runs, and less than the whole
/// identity — a pid with no start time, or a file from before the boot id existed with no boot
/// to tie the pair to — names no process anybody can find alive, so it fails closed like a dead
/// one.
fn names_a_live_shell(doc: &serde_json::Value) -> bool {
    let pid = doc.get("shell_pid").and_then(|v| v.as_u64());
    let start = doc.get("shell_start_ticks").and_then(|v| v.as_u64());
    let boot = doc.get("boot_id").and_then(|v| v.as_str());
    let (Some(pid), Some(start), Some(boot)) = (pid, start, boot) else {
        return pid.is_none() && start.is_none() && boot.is_none();
    };
    let Ok(pid) = u32::try_from(pid) else { return false };
    let Some(this_boot) = boot_id() else { return false };
    if boot.trim() != this_boot {
        return false;
    }
    match proc_stat(pid) {
        // A zombie has exited but not been reaped: it keeps its pid and its start time in
        // /proc, and the shell behind them is gone all the same. `X` is the kernel's own
        // "dead", which some kernels show instead of removing the entry.
        Some((state, started)) => started == start && state != 'Z' && state != 'X',
        None => false,
    }
}

/// Read the mode out of what the shell wrote. Public so the shell's own test can prove that
/// what it writes is what every app will read.
///
/// `now_unix` is for a bypass, of either kind. The shell folds an expired bypass back on its own
/// tick and rewrites the file, but a shell that crashed mid-bypass leaves a file saying `bypass` with
/// nobody left to fold it — so the file carries when the bypass ends and this honours it. A
/// bypass "until restart" carries no end and is trusted while the shell that wrote the file is
/// running: the file names that shell and the boot it wrote in, and this checks the name
/// against the process table and the machine's boot id, so a shell that died — and a machine
/// that rebooted — leave `ask` behind rather than its last mode (#154, #333).
pub fn mode_from(text: &str, now_unix: u64) -> Mode {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else {
        tracing::warn!(kind = DEFAULT_MODE, "the mode file is not JSON; using the default mode");
        return Mode::named(DEFAULT_MODE);
    };
    if !names_a_live_shell(&doc) {
        // The rules go with the shell: "allow for this session" was an answer to cards a
        // process that is gone will never raise again.
        tracing::warn!(kind = DEFAULT_MODE, "the mode file names a shell that is not running; using the default mode");
        return Mode::named(DEFAULT_MODE);
    }
    let is_mode = |name: &str| MODES.iter().any(|(m, _)| *m == name);
    // The old `bypass` (still asked before what cannot be undone) is Auto now (#1687).
    let legacy = |name: &str| if name == "bypass" { "auto".to_string() } else { name.to_string() };
    let mut name = legacy(doc["mode"].as_str().unwrap_or(""));
    if !is_mode(&name) {
        tracing::warn!(kind = DEFAULT_MODE, "the mode file names no mode this OS defines; using the default mode");
        name = DEFAULT_MODE.to_string();
    }
    // A bypass whose deadline has passed has lowered the mode. Session rules survive a drop to
    // auto (#1353) and go on a drop to ask or plan, as in the shell's `mind_mode` — dropped
    // here too, since the file still lists them until the shell's next write.
    let mut lapsed = false;
    if is_bypass(&name) {
        if let Some(until) = doc["bypass_expires_unix"].as_u64() {
            if now_unix >= until {
                lapsed = true;
                // What it falls back to is never a bypass: the shell never writes one there, and
                // a file that says so has had a hand in it.
                let previous = legacy(doc["previous"].as_str().unwrap_or(DEFAULT_MODE));
                let previous = previous.as_str();
                name = if is_mode(previous) && !is_bypass(previous) {
                    previous.to_string()
                } else {
                    DEFAULT_MODE.to_string()
                };
            }
        }
    }
    let pairs = |key: &str| -> Vec<(String, String)> {
        doc[key]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|r| {
                        Some((r["app"].as_str()?.to_string(), r["action"].as_str()?.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    // Ending Bypass clears the session rules, wherever it lands (#1687): the file still lists them
    // until the shell's next write, so a lapsed one is read as having none.
    let session_rules: Vec<(String, String, String)> = if lapsed {
        Vec::new()
    } else {
        doc["session_rules"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|r| {
                        Some((
                            r["app"].as_str()?.to_string(),
                            r["action"].as_str()?.to_string(),
                            // A rule from a shell that did not name the agent covers only a caller that runs as none.
                            r["agent"].as_str().unwrap_or("").to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    // The standing rules are not a lowering's to clear: they are the administrator's, and they
    // answer in auto — which is what a bypass most often lapses back to — as they did in the
    // bypass. `Mode::standing_covers` holds them to auto and the bypasses whatever the name is
    // now, so one that lapsed back to ask answers nothing.
    let standing_rules = pairs("standing_rules");
    Mode { name, session_rules, agent: String::new(), standing_rules }
}

// ── Spending a grant ────────────────────────────────────────────────

/// Who the call that carries a grant arrived as (#182): the agent token that rode beside `args`
/// on the `app.act`, and the pid the kernel stamped on that call.
///
/// A grant is for the agent it was asked for, and the shell can only hold that line if the spend
/// says who is spending. The pid travels with the token because the shell believes a token only
/// from the process tree it was issued into — and by the time a forwarded spend reaches the
/// shell, the socket peer is the app doing the forwarding, not the process the token rode in
/// from. So the app hands over the kernel's own account of that process, and the shell resolves
/// the token against it the same way it would have resolved it at the door.
#[derive(Clone, Debug)]
pub struct CallingAgent {
    /// What rode beside `args`, never among them.
    pub token: String,
    /// The kernel's account of the process that sent it — `None` when the call arrived with no
    /// process the kernel could name, which the shell's resolver refuses as it always has.
    pub pid: Option<u32>,
}

/// How this process spends a grant: the id and the exact triple in, who the call arrived as
/// (`None` for a caller that runs as no agent), and either it is burned or the reason it was not.
type Spender =
    dyn Fn(&str, &str, &str, &serde_json::Value, Option<&CallingAgent>) -> Result<(), String>
        + Send
        + Sync;

static SPENDER: OnceLock<Box<Spender>> = OnceLock::new();

/// How long a dispatch waits for the shell to spend a grant. One hop to the shell's UI thread
/// and back; anything slower is a shell that is not answering, and the honest outcome then is
/// a refusal that says so, not a handler that ran on a grant nobody checked.
const GRANT_ROUNDTRIP: Duration = Duration::from_secs(5);


/// Install the function this process spends grants with.
///
/// The shell calls this once, with its own in-process spender over the store it IS — asking
/// itself over its own socket from its own RPC thread is a call that cannot be answered until
/// the call returns. Every other process leaves it unset and spends grants over the shell's
/// socket. A second call changes nothing: the store does not move.
pub fn spend_grants_with(
    spend: impl Fn(&str, &str, &str, &serde_json::Value, Option<&CallingAgent>) -> Result<(), String>
        + Send
        + Sync
        + 'static,
) {
    let _ = SPENDER.set(Box::new(spend));
}

/// Burn `id` for exactly `app.action(args)`, or say why it could not be.
///
/// Through the shell's published `consume_approval`, which is what the bridge used to call
/// itself before running the action. The check is the shell's — granted, unspent, unexpired,
/// bound to this app, this action and these arguments — and the refusal is the shell's own
/// sentence, which already names the part that differed.
///
/// And only to the shell. Whatever answers `consume_approval` decides whether a person's Allow
/// stands behind this call, so before the grant is written to the socket the process listening on
/// it must be a `yantrik-ui` binary (`owner::must_be_the_shell`, from `SO_PEERCRED` and
/// `/proc/<pid>/exe`). Anything else that bound `app-shell.sock` is refused and never sees it.
///
/// The agent the call arrived as rides along (#182): without it the shell cannot tell whose
/// grant this is being spent for, and a request id handed to another agent would spend it. A
/// caller that runs as no agent — the person's own `yos act` — sends `None` and is let through
/// as before.
fn spend_grant(
    id: &str,
    app: &str,
    action: &str,
    args: &serde_json::Value,
    caller: Option<&CallingAgent>,
) -> Result<(), String> {
    if let Some(spend) = SPENDER.get() {
        return spend(id, app, action, args, caller);
    }
    SyncRpcClient::to_the_shell()
        .with_timeout(GRANT_ROUNDTRIP)
        .call("app.act", spend_params(id, app, action, args, caller))
        .map(|_| ())
        .map_err(|e| e.message)
}

/// The `app.act` that carries a spend to the shell: `consume_approval` with the grant's exact
/// triple, and the calling agent beside it (#182) — the token where every agent token rides,
/// beside `args`, and the pid the kernel stamped on the call it arrived in among the arguments,
/// because the peer of this forwarded call is the app and the shell checks a token against the
/// process tree it was issued into.
fn spend_params(
    id: &str,
    app: &str,
    action: &str,
    args: &serde_json::Value,
    caller: Option<&CallingAgent>,
) -> serde_json::Value {
    let mut params = serde_json::json!({
        "action": "consume_approval",
        "args": { "request_id": id, "app": app, "action": action, "args_json": args },
    });
    if let Some(caller) = caller {
        params[AGENT_TOKEN] = serde_json::json!(caller.token);
        if let Some(pid) = caller.pid {
            params["args"]["caller_pid"] = serde_json::json!(pid);
        }
    }
    params
}

/// May the caller spend request `id`, which was asked for `asked_for` (empty: for no agent), for
/// `app.action`?
///
/// The one rule, pure, shared by the shell's `consume_approval` and by every test stand-in for
/// it, so the two cannot drift apart (#1348: a stand-in stricter than the shell passed a test the
/// shell would have failed). `calling` is who the call arrived as:
///
/// - `None`: no agent token came with the call. It spends a grant that was asked for no agent. A
///   grant an AGENT asked for is spent by it **only when the action is not strict**
///   ([`crate::always_asked::strict_about_agents`], today `shell.send_mail`): for a strict action
///   leaving the token out must not pass as the companion. For any other action a call that names
///   no agent spends as no agent, as it always has, because the Python surfaces spend that way
///   until the shell can tell a surface it launched (#466, #1640).
/// - `Some(Err(_))`: a token came and was not believed. It spends nothing.
/// - `Some(Ok(agent))`: that agent spends what was asked for it, and nothing else. A grant asked
///   for no agent is not an agent's to spend; a child handed its parent's id is refused.
pub fn grant_belongs(
    id: &str,
    asked_for: &str,
    calling: Option<Result<&str, &str>>,
    app: &str,
    action: &str,
) -> Result<(), String> {
    let not_yours = || {
        format!(
            "`{id}` was asked for {}, not for the agent making this call. A grant is not handed \
             from one agent to another — ask for your own. Nothing was authorised.",
            if asked_for.is_empty() { "by a caller that runs as no agent".to_string() } else { format!("agent `{asked_for}`") }
        )
    };
    match calling {
        None if asked_for.is_empty() => Ok(()),
        None if !crate::always_asked::strict_about_agents(app, action) => Ok(()),
        None => Err(not_yours()),
        Some(Err(_)) => Err(format!(
            "the agent token that came with this call was not believed, so `{id}` was not spent. \
             Nothing was authorised."
        )),
        Some(Ok(agent)) if agent == asked_for => Ok(()),
        Some(Ok(_)) => Err(not_yours()),
    }
}

/// The grant an `app.act` call carries: the `request_id` the shell answered `request_approval`
/// with, once a person has pressed Allow. Optional, and deliberately so — most calls need none —
/// and an empty one is none.
pub fn grant_of(params: &serde_json::Value) -> Option<String> {
    params
        .get("grant")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_string)
}

/// The key an agent token travels under: beside `args` on `app.act`, never inside them.
///
/// A mind running as one of the person's agents carries a token its harness was given. `args` is
/// what gets shown and kept — the approval card draws it, the audit log writes it, and a grant is
/// bound to it here — so a token among them is a token anyone reading the screen or the log can
/// replay. What the token is worth is the handler's business; the dispatch only carries it (see
/// `yantrik_app_runtime::control::agent_token`).
pub const AGENT_TOKEN: &str = "agent_token";

/// The token a call carries, from beside its `args` — and any copy inside `args` taken out.
///
/// Call it before anything reads `args`, and before a grant is spent against them: what a grant
/// is bound to is the arguments, and a token is not one. The copy inside is removed and NOT used.
/// Defence in depth: whatever put it there has already shown it to anything that prints the
/// arguments, and honouring it would teach callers that the arguments are a place a token may go.
pub fn agent_token_of(params: &serde_json::Value, args: &mut serde_json::Value) -> Option<String> {
    if args.as_object_mut().and_then(|given| given.remove(AGENT_TOKEN)).is_some() {
        tracing::warn!(
            "an agent token arrived inside `args`; it was removed and not used. It travels beside \
             `args` on app.act, never among them"
        );
    }
    params
        .get(AGENT_TOKEN)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

// ── The decision ────────────────────────────────────────────────────

/// Declared reads that save, switch or open something in the person's window on the way. Each is a
/// read at the desk, where the person sees it happen. From a phone nobody is there to see it.
const NOT_FROM_A_PHONE: &[(&str, &[&str])] = &[
    ("notes", &["open_note", "reload", "preview", "focus", "set_folder", "open_in_new_window"]),
    ("calendar", &["set_view", "select_day", "show_date", "show_month", "go_to_today"]),
];

/// Apps of which nothing at all is read for a phone: what they hold never goes out that way, so a
/// mind is told at once instead of reading it and being held back.
const NO_APP_FOR_A_PHONE: &[&str] = &["email"];

/// Whether `app.action` is a read for a request from a phone: declared one, and on neither list.
pub fn reads_for_a_phone(app: &str, action: &str, kind: Option<ActionKind>) -> bool {
    kind == Some(ActionKind::Read)
        && !NO_APP_FOR_A_PHONE.iter().any(|a| a.eq_ignore_ascii_case(app))
        && !NOT_FROM_A_PHONE.iter().any(|(a, actions)| a.eq_ignore_ascii_case(app) && actions.contains(&action))
}

/// A restriction on one verified call, separate from the person's mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalHold {
    Phone(usize),
    Heard { phone: Option<usize> },
    HeardChange,
    /// Asked from a phone: only what the surface declares a read, and no card for the rest.
    Away { phone: Option<usize> },
}

/// What a bridge tells and asks the shell about a conversation's marks. It carries nothing out and
/// changes nothing of the person's, and a read from a phone is not given without it.
const BOOKKEEPING: [(&str, &str); 2] = [("shell", "taint_mark"), ("shell", "taint_scope")];

/// What is known about one call before its action runs: the ceiling and the mode as the files
/// say them, and whether a grant was attached and spent.
#[derive(Clone, Debug)]
pub struct Authority {
    pub ceiling: String,
    pub mode: Mode,
    /// A grant was attached to the call and the shell spent it. Never true for a grant the
    /// shell refused: that refusal ends the call.
    pub granted: bool,
    /// A phone has a grade threshold. A hands-free turn needs a press even in Bypass.
    pub asks_above: Option<ApprovalHold>,
}

impl Authority {
    /// The ceiling and the mode as the files say them now, and no grant yet.
    ///
    /// Both are IO. A window builds this on its RPC thread, never on the one that paints; a
    /// service builds it in its handler. Tests build the struct instead, so the machine running
    /// them lends them neither its ceiling nor its mode.
    pub fn now() -> Authority {
        Authority { ceiling: configured_ceiling(), mode: configured_mode(), granted: false, asks_above: None }
    }

    /// Hold the call to `reach`'s `asks_above`, when its agent's reach has one.
    ///
    /// The agent is the shell's verified one for the call's token ([`crate::reach::Held::agent`]),
    /// a desk agent's included. A caller with no token has none (`""`); one whose token the shell
    /// did not name has [`UNVERIFIED_AGENT`], which no session rule covers (#1687).
    pub fn held_by(&mut self, held: &crate::reach::Held) {
        self.mode.agent = match (&held.agent, held.tokened) {
            (Some(agent), _) => agent.clone(),
            (None, true) => UNVERIFIED_AGENT.to_string(),
            (None, false) => String::new(),
        };
        let reach = held.reach.as_ref();
        let phone = reach.and_then(|r| r.asks_above.as_deref()).map(|level| grade(level).unwrap_or(0));
        self.asks_above = match held.origin {
            Some(Origin::Phone) => Some(ApprovalHold::Away { phone }),
            Some(Origin::Heard) => Some(ApprovalHold::Heard { phone }),
            Some(Origin::Pressed | Origin::Program) | None => phone.map(ApprovalHold::Phone),
        };
    }

    /// Use only the kind published by the dispatching surface. Reads keep the
    /// ordinary phone and mode checks. Legacy doors without kinds use grades.
    pub fn for_action(&self, app_id: &str, action: &str, kind: Option<ActionKind>) -> std::borrow::Cow<'_, Self> {
        use std::borrow::Cow;
        let (Some(hold @ (ApprovalHold::Heard { phone } | ApprovalHold::Away { phone })), Some(kind)) = (self.asks_above, kind) else {
            return Cow::Borrowed(self);
        };
        let mut bound = self.clone();
        bound.asks_above = match (kind, hold) {
            (_, ApprovalHold::Away { .. }) if !reads_for_a_phone(app_id, action, Some(kind)) => Some(hold),
            (ActionKind::Read, _) => phone.map(ApprovalHold::Phone),
            _ => Some(ApprovalHold::HeardChange),
        };
        Cow::Owned(bound)
    }

    /// Spend grant `id` for exactly `app_id.action(args)`, whose surface grades it `graded` —
    /// but only if the ceiling lets that grade be used at all.
    ///
    /// The ceiling first, because a grant spent on an act the ceiling then refuses is a
    /// person's Allow used up on nothing (#154): the card said yes, the act never ran, and the
    /// grant cannot be offered again. So above the ceiling this answers with the ceiling's own
    /// refusal and the grant is left for the shell to hold. Any grant attached is spent once the
    /// ceiling passes, whether or not the mode would have asked: a replayed, swapped or invented
    /// grant ends the call here, in the shell's words, rather than being ignored.
    ///
    /// `caller` is the agent this call arrived as, handed to the spend so the shell can refuse a
    /// grant spent by an agent it was not asked for (#182); `None` for a caller that runs as no
    /// agent.
    pub fn spend(
        &mut self,
        id: &str,
        app_id: &str,
        action: &str,
        graded: &str,
        args: &serde_json::Value,
        caller: Option<&CallingAgent>,
    ) -> Result<(), String> {
        within_ceiling(&self.ceiling, app_id, action, graded)?;
        spend_grant(id, app_id, action, args, caller).map_err(|why| {
            format!(
                "GRANT: `{id}` does not authorise {app_id}.{action} — {why} Nothing was run; \
                 a grant covers one action, once, with the arguments the person was shown."
            )
        })?;
        self.granted = true;
        Ok(())
    }
}

/// May `app_id.action`, graded `graded` and described as `purpose` by the surface that offers
/// it, run under `authority`?
///
/// The ceiling, then the mode — on the grade and the action's own description alone, before the
/// arguments, the revision guard or the handler, because "may this caller use this action at
/// all" is a question about the action, and answering a narrower question first would mean doing
/// work for a call that was never allowed. Pure: no file is read and nothing is spent here, so a
/// window's UI thread can call it inside the same turn of the event loop as the handler.
///
/// `purpose` is the description the surface publishes for the action — the sentence a person
/// reads on the approval card — not anything the caller sent. [`unrecoverable`] reads it.
pub fn decide(
    authority: &Authority,
    app_id: &str,
    action: &str,
    graded: &str,
    purpose: &str,
) -> Result<(), String> {
    decide_as(authority, app_id, app_id, action, graded, purpose)
}

/// [`decide`] for a surface that is served as more than one window of its app: `rule_app` is the
/// name a grant is spent as (`terminal#2` for a Mind's window 2, the plain app otherwise, see
/// `grant_app_for` in the framework), and the session-rule and standing-rule lookups use it, so a
/// rule made from a window's card is honoured by that window only and a rule for the person's
/// `terminal` by no Mind window. The ceiling, the grade, the always-asked list and the ceiling
/// keep reading `app_id`: they are rules about the app, not about one window of it.
pub fn decide_as(
    authority: &Authority,
    app_id: &str,
    rule_app: &str,
    action: &str,
    graded: &str,
    purpose: &str,
) -> Result<(), String> {
    let level = within_ceiling(&authority.ceiling, app_id, action, graded)?;

    // Asked from a phone, and not a read: no mode, no grant and no rule lets it through.
    if matches!(authority.asks_above, Some(ApprovalHold::Away { .. })) && !BOOKKEEPING.contains(&(app_id, action)) {
        return Err(only_reads_from_a_phone(&format!("{app_id}.{action}")));
    }

    // The mode, and the grant that stands in for it. After the ceiling — no mode and no grant
    // reaches past that. A grant is a person's Allow for exactly this call, and it answers every
    // question below. Nothing here asks anybody: raising the card is the shell's, and the
    // caller's job is to have done it (`yos act` does it for a caller that has not).
    if authority.granted {
        return Ok(());
    }
    let mode = &authority.mode;

    // The shell has already verified the request. Only a grant spent for these
    // arguments can satisfy it. Do not loosen Plan or borrow a session rule.
    let needs_press = match authority.asks_above {
        Some(ApprovalHold::HeardChange) => true,
        Some(ApprovalHold::Heard { .. }) => level > 0,
        _ => false,
    };
    if needs_press {
        return Err(format!("GRANT: {app_id}.{action} needs one press on the desktop for this request. Ask with request_approval. Nothing was run."));
    }

    // An action that declares it is the person's to allow every time ([`ALWAYS_ASKS`]) runs only
    // with a grant: no mode but full bypass (which asks nothing, #1357), no session rule and no standing rule stands in. After
    // the ceiling (above); `safe` is exempt, as for the other sentences.
    if level > 0 && always_asks(purpose) && mode.name != "bypass_all" {
        return Err(grant_refusal(app_id, action, graded, mode, Why::Always, None));
    }

    // The app's own sentence, and the one input here that is not a grade. `safe` is excluded:
    // a read destroys nothing, so wording that happens to match cannot turn a look into a
    // question. The shell's `Modes::decide` and the bridge's `decide` draw the same line.
    let irreversible = level > 0 && (unrecoverable(purpose) || always_asked(app_id, action));
    // And the app's word that the action runs whatever it is given (Pranab's decision of 29
    // September 2026). Cannot-be-undone wins where an action says both: that one always asks,
    // and this one is answered by a session rule.
    let open = level > 0 && !irreversible && open_ended(purpose);

    // Every mode runs what its column says, never less than the socket floor — both bypasses
    // run every grade — and every mode but full bypass asks about anything the app says cannot
    // be undone, and about anything it says runs whatever it is given. Bypass is "stop asking
    // me, except before what an app marks as impossible to undo" (commands run unasked, #1353); full
    // bypass is "stop asking me anything" (decision D on #1353: `always_asked` included).
    let asks = (irreversible && mode.asks_before_what_cannot_be_undone())
        || (open && mode.asks_before_open_ended())
        || level > mode.allows().max(grade(SOCKET_FLOOR).unwrap());
    // Held from a phone: above its level it asks in every mode but full bypass, which asks
    // nothing (the owner's "any approvals", #1357), and a card is raised for it.
    let held_above = match authority.asks_above {
        Some(ApprovalHold::Phone(above)) if level > above && mode.name != BYPASS => Some(above),
        _ => None,
    };
    let held = held_above.is_some();
    if !asks && !held {
        return Ok(());
    }

    // A session rule is the person's standing answer for this one action and covers it the way a
    // grant would — an open-ended one included, which is the point of asking about those once —
    // except for an action that cannot be undone, which the card never offers a rule for, except
    // in plan mode, which raises no card and so has no standing answers, and except for a call
    // held from a phone: an Allow given at the desk is not given to a phone.
    let plan = mode.allows() == 0;
    if !held && !plan && !irreversible && mode.covers(rule_app, action) {
        return Ok(());
    }
    // And the administrator's standing rule (15 October 2026): the same answer, within the same
    // limits and two more — auto or a bypass only, never `dangerous` ([`Mode::standing_covers`]).
    // A call held from a phone is still held: the administrator answered for the desk.
    if !held && !irreversible && mode.standing_covers(rule_app, action, level) {
        return Ok(());
    }
    // In plan mode a held call is refused as plan refuses, with no card: the person's strictest
    // setting is not loosened for a phone. Anywhere else a held call is refused for the hold,
    // and says so — in full bypass the hold is the only reason there is.
    // A listed action that asks is refused with the always-asked wording unless its own
    // description says it cannot be undone: neither half of the other sentence is true for it.
    let why = if irreversible && level > 0 && !unrecoverable(purpose) && always_asked(app_id, action) {
        Why::Always
    } else if irreversible {
        Why::CannotBeUndone
    } else if open && mode.asks_before_open_ended() {
        Why::OpenEnded
    } else {
        Why::Grade
    };
    Err(grant_refusal(app_id, action, graded, mode, why, held_above))
}

/// The one sentence for what a request from a phone may not do. No `GRANT:` in front: a caller that
/// branches on that word would ask for a card, and there is none for this.
pub fn only_reads_from_a_phone(what: &str) -> String {
    format!("PHONE: {what} was asked from the person's phone, where a mind may only read. Nothing was run and nobody was asked.")
}

/// Which of the mode's reasons a refusal names. The grade is the default one; the other two are
/// the app's own sentence, and each is named when it applies because each changes what a session
/// rule does — one is never answered by a rule, the other is answered by one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    Grade,
    CannotBeUndone,
    OpenEnded,
    /// The action declared [`ALWAYS_ASKS`].
    Always,
}

/// The whole rule for one call, for a caller that holds the grade where it holds the call.
///
/// A service answering `app.act` in its own handler calls this before it dispatches, with the
/// grade and description from the same table it hands `describe_json` — so what a caller is shown
/// is what is enforced. The ceiling, then the grant (spent only past the ceiling), then the mode:
/// the steps a window's dispatch takes, in its order, with its sentences.
pub fn permit(
    authority: &mut Authority,
    app_id: &str,
    action: &str,
    graded: &str,
    purpose: &str,
    args: &serde_json::Value,
    grant: Option<&str>,
    caller: Option<&CallingAgent>,
) -> Result<(), String> {
    if let Some(id) = grant {
        authority.spend(id, app_id, action, graded, args, caller)?;
    }
    decide(authority, app_id, action, graded, purpose)
}

/// Where `graded` sits on the ladder, or the ceiling's refusal. An unrecognised ceiling falls
/// back to the default rather than failing open — the choice the companion's `parse_permission`
/// makes — and an unrecognised grade is refused rather than waved through: a typo in a
/// `.risk(...)` must fail closed, or the typo silently becomes an exemption.
fn within_ceiling(ceiling: &str, app_id: &str, action: &str, graded: &str) -> Result<usize, String> {
    let Some(within) = permits(ceiling, graded) else {
        return Err(format!(
            "CEILING: {}.{} is graded `{}`, which is not a level this OS defines ({}), \
             so it was not run.",
            app_id,
            action,
            graded,
            LADDER.join(" < ")
        ));
    };
    let level = grade(graded).unwrap_or_default();
    if !within {
        return Err(format!(
            "CEILING: {app_id}.{action} is graded `{graded}`, above this machine's `{ceiling}` \
             ceiling (`tool_permission` in ~/.config/yantrik/settings.yaml), so it was not \
             run. An action at that grade needs a person to authorise it directly — raise \
             the ceiling in Settings if that is the intent."
        ));
    }
    Ok(level)
}

/// The refusal for a call above what the mode allows, with no grant to stand in for it.
///
/// It says how to get one, because the caller reading it is usually a program — `yos`, or a
/// mind with a terminal — and "no" without a way forward is what teaches a program to look for
/// another door. `GRANT:` in front so a caller can branch on it the way it branches on
/// `CEILING:` and `STALE:`; `yos act` does, and asks on the caller's behalf. Every variant says
/// "graded `<grade>`", which is where `yos act` reads the grade to ask with.
///
/// Seven sentences: plan or not; whether the reason is the grade, the app's own word that the
/// action cannot be undone, or its word that the action runs whatever it is given; and — outside
/// plan — a call held from the person's phone. The second reason is named when it applies,
/// because it is the one a session rule does not answer — a caller holding a rule for the action
/// needs to know why the rule did not cover it. The third says the opposite: that the card can
/// allow it for the session, so the next call need not ask (not for a `dangerous` one, which the
/// card never offers a standing yes for). The hold is
/// named whenever there is one (`held` is the level on [`LADDER`] it asks above), because it is
/// true in every mode and in full bypass it is the only reason: saying "full bypass asks before
/// anything that cannot be undone" there would be false.
fn grant_refusal(
    app: &str,
    action: &str,
    graded: &str,
    mode: &Mode,
    why: Why,
    held: Option<usize>,
) -> String {
    const HOW: &str = "Ask the shell for approval first (`request_approval` with this app, action \
         and these exact arguments, poll `approval_status`, then send the granted request_id as \
         `grant` on app.act — `yos act` does all of that for you), or have the person at the \
         machine press Allow when the card appears.";
    const PLAN: &str = "Say what you would do and let the person decide; they switch the mode \
         from the chip in the status bar.";
    let final_word = "its own description says it cannot be undone";
    let open_word = "its own description says what it runs can do anything you can";
    if let (Some(above), false) = (held, mode.name == "plan") {
        return format!(
            "GRANT: {app}.{action} is graded `{graded}` and this call answers a turn from the \
             person's phone, which asks before anything above `{above}` whatever the mode — so \
             it was not run. {HOW}",
            above = LADDER[above.min(LADDER.len() - 1)],
        );
    }
    match (mode.name == "plan", why) {
        (true, Why::Grade) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and this machine is in plan mode, which \
             raises no card for anything above `{SOCKET_FLOOR}` — so it was not run. {PLAN}"
        ),
        (true, Why::CannotBeUndone) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and {final_word}, and this machine is in \
             plan mode, which raises no card for that — so it was not run. {PLAN}"
        ),
        (true, Why::Always) => format!(
            "GRANT: {app}.{action} is the person's to allow on a card, and this machine is in plan mode, which raises none — so it was not run. {PLAN}"
        ),
        (false, Why::Always) => format!(
            "GRANT: {app}.{action} is the person's to allow on a card every time, in every mode and whatever was allowed for the session before — so it was not run. {HOW}"
        ),
        (true, Why::OpenEnded) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and {open_word}, and this machine is in \
             plan mode, which raises no card for that — so it was not run. {PLAN}"
        ),
        (false, Why::OpenEnded) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and {open_word}, and this machine is in \
             {mode} mode, which asks once before running anything like that — so it was not \
             run. {HOW}{session}",
            mode = mode.name,
            session = if graded == "dangerous" {
                ""
            } else {
                " Allowed for this session from the card, the calls after it run unasked until \
                 the shell restarts."
            },
        ),
        (false, Why::Grade) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and this machine is in {mode} mode, which \
             runs nothing above `{allowed}` without asking — so it was not run. {HOW}",
            mode = mode.name,
            allowed = LADDER[mode.allows().max(grade(SOCKET_FLOOR).unwrap())],
        ),
        (false, Why::CannotBeUndone) => format!(
            "GRANT: {app}.{action} is graded `{graded}` and {final_word}, and this machine is in \
             {mode} mode, which asks before anything that cannot be undone — so it was not run. \
             {HOW}",
            mode = mode.name,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The administrator's standing rules (15 October 2026): read from the file under their own
    /// name, they answer what a session rule answers in auto and either bypass, and nothing in
    /// ask or plan, nothing `dangerous`, nothing that cannot be undone, nothing past the ceiling,
    /// and nothing held from a phone.
    #[test]
    fn a_standing_rule_answers_only_where_a_session_rule_could_and_only_in_auto_or_a_bypass() {
        let run = "Run a command line in its own terminal. What it runs can do anything you can.";
        let gone = "Take an event off the calendar. It is not recoverable";
        let with = |ceiling: &str, mode: &str| {
            let mut a = at(ceiling, mode);
            a.mode.standing_rules =
                vec![("shell".into(), "agent_run".into()), ("calendar".into(), "delete_event".into())];
            a
        };
        for mode in ["plan", "ask", "auto", "bypass_all"] {
            let ruled = with("dangerous", mode);
            let got = decide(&ruled, "shell", "agent_run", "sensitive", run);
            let should = matches!(mode, "auto" | "bypass_all");
            assert_eq!(got.is_ok(), should, "{mode}: {got:?}");
            // Only its own action.
            assert_eq!(decide(&ruled, "terminal", "run", "sensitive", run).is_ok(), mode == "bypass_all", "{mode}");
            let dangerous = decide(&ruled, "shell", "agent_run", "dangerous", run);
            assert_eq!(dangerous.is_ok(), mode == "bypass_all", "{mode}: {dangerous:?}");
            // Never what cannot be undone.
            let deleted = decide(&ruled, "calendar", "delete_event", "sensitive", gone);
            assert_eq!(deleted.is_ok(), mode == "bypass_all", "{mode}: {deleted:?}");
            // Never past the ceiling.
            let capped = decide(&with("standard", mode), "shell", "agent_run", "sensitive", run).unwrap_err();
            assert!(capped.starts_with("CEILING:"), "{mode}: {capped}");
            // And not for a call held from the phone, except in full bypass, which asks nothing.
            let mut held = with("dangerous", mode);
            held.asks_above = Some(ApprovalHold::Phone(0));
            assert_eq!(decide(&held, "shell", "agent_run", "sensitive", run).is_ok(), mode == "bypass_all", "{mode}");
        }

        // From the file: under their own key, beside the session rules, and still read after a
        // bypass lapses — back to auto they answer, back to ask they do not.
        let now = 1_800_000_000u64;
        let doc = |previous: &str| {
            format!(
                r#"{{"mode":"bypass_all","previous":"{previous}","bypass_expires_unix":{now},"session_rules":[{{"app":"files","action":"move"}}],"standing_rules":[{{"app":"shell","action":"agent_run"}}]}}"#
            )
        };
        let read = mode_from(&doc("auto"), now - 1);
        assert_eq!(read.standing_rules, vec![("shell".to_string(), "agent_run".to_string())]);
        assert_eq!(read.session_rules.len(), 1);
        let lapsed = mode_from(&doc("auto"), now);
        assert_eq!((lapsed.name.as_str(), lapsed.session_rules.len()), ("auto", 0), "ending Bypass clears the session rules");
        assert!(lapsed.standing_covers("shell", "agent_run", 2));
        let lapsed = mode_from(&doc("ask"), now);
        assert!(!lapsed.standing_covers("shell", "agent_run", 2));
        // A file from before them has none.
        assert!(mode_from(r#"{"mode":"auto","session_rules":[]}"#, now).standing_rules.is_empty());
    }

    #[test]
    fn a_call_held_from_a_phone_asks_above_its_level_in_every_mode_but_full_bypass() {
        for mode in ["plan", "ask", "auto"] {
            let mut held = at("dangerous", mode);
            held.asks_above = Some(ApprovalHold::Phone(0));
            assert!(decide(&held, "notes", "list_notes", "safe", "List them").is_ok(), "{mode}: a read runs");
            let err = decide(&held, "notes", "new_note", "standard", "Make a note").unwrap_err();
            assert!(err.starts_with("GRANT:"), "{mode}: asked: {err}");
            if mode != "plan" {
                assert!(err.contains("request_approval"), "{mode}: a card is asked for: {err}");
            }
            held.granted = true;
            assert!(decide(&held, "notes", "new_note", "standard", "Make a note").is_ok(), "{mode}: the person's Allow runs it");
        }
        // Full bypass asks nothing, "any approvals" included (#1357, round 4): the hold runs there
        // (audited by the shell), on an action that cannot be undone as on a plain one.
        let mut full = at("dangerous", "bypass_all");
        full.asks_above = Some(ApprovalHold::Phone(0));
        assert!(decide(&full, "calendar", "delete_event", "sensitive", "Take an event off the calendar. It is not recoverable").is_ok());
        assert!(decide(&full, "notes", "new_note", "standard", "Make a note").is_ok());
        // Auto keeps the hold's own sentence.
        let mut plain = at("dangerous", "auto");
        plain.asks_above = Some(ApprovalHold::Phone(0));
        let err = decide(&plain, "notes", "new_note", "standard", "Make a note").unwrap_err();
        assert!(err.contains("answers a turn from the person's phone"), "{err}");
        // Plan keeps plan's own sentence: it raises no card, for a phone or anybody.
        let mut planned = at("dangerous", "plan");
        planned.asks_above = Some(ApprovalHold::Phone(0));
        let err = decide(&planned, "notes", "new_note", "standard", "Make a note").unwrap_err();
        assert!(err.contains("plan mode") && !err.contains("phone"), "{err}");

        // A standing yes given at the desk is not given to a phone.
        let ruled = Authority {
            ceiling: "dangerous".into(),
            mode: Mode { name: "auto".into(), session_rules: vec![("notes".into(), "new_note".into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
            granted: false,
            asks_above: Some(ApprovalHold::Phone(0)),
        };
        assert!(decide(&ruled, "notes", "new_note", "standard", "Make a note").is_err());
    }

    fn at(ceiling: &str, mode: &str) -> Authority {
        Authority { ceiling: ceiling.into(), mode: Mode::named(mode), granted: false, asks_above: None }
    }

    /// What System Monitor publishes for `kill_process`. Recoverable wording, so these tests are
    /// about the grade; the description's own rule has tests of its own below.
    const KILL: &str = "End a running process by pid";

    /// A stand-in for the shell's store: `ok-*` ids hold once, for exactly
    /// `system-monitor.kill_process {"pid": 42}`; anything else is refused in the shell's words.
    /// Installed once, because the spender is process-wide as the shell's is.
    fn spend_through_a_stand_in_shell() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let spent = std::sync::Mutex::new(std::collections::HashSet::<String>::new());
            spend_grants_with(move |id, app, action, args, _caller| {
                if !id.starts_with("ok-") {
                    return Err(format!("no approval request `{id}`."));
                }
                if app != "system-monitor" || action != "kill_process" || *args != serde_json::json!({"pid": 42}) {
                    return Err(format!("`{id}` was approved for another call, and this call carries {args}."));
                }
                let mut spent = spent.lock().unwrap_or_else(|e| e.into_inner());
                if !spent.insert(id.to_string()) {
                    return Err(format!("`{id}` was already used."));
                }
                Ok(())
            });
        });
    }

    #[test]
    fn the_order_is_ceiling_then_mode_and_each_says_which_it_was() {
        let err = decide(&at("sensitive", "bypass_all"), "system-monitor", "kill_process", "dangerous", KILL).unwrap_err();
        assert!(err.starts_with("CEILING:") && err.contains("above this machine's `sensitive`"), "{err}");

        let err = decide(&at("dangerous", "ask"), "system-monitor", "kill_process", "dangerous", KILL).unwrap_err();
        assert!(err.starts_with("GRANT:") && err.contains("ask mode"), "{err}");

        assert!(decide(&at("dangerous", "bypass_all"), "system-monitor", "kill_process", "dangerous", KILL).is_ok());
        let err = decide(&at("sensitive", "bypass_all"), "system-monitor", "kill_process", "dangerous", KILL).unwrap_err();
        assert!(err.starts_with("CEILING:"), "full bypass does not reach past the ceiling either: {err}");
        let mut granted = at("dangerous", "ask");
        granted.granted = true;
        assert!(decide(&granted, "system-monitor", "kill_process", "dangerous", KILL).is_ok());
    }

    #[test]
    fn standard_is_the_floor_in_every_mode_and_the_ceiling_still_binds_it() {
        for mode in ["plan", "ask", "auto", "bypass_all"] {
            assert!(decide(&at("sensitive", mode), "notifications", "notify", "standard", "Post a notification").is_ok(), "{mode}");
        }
        let err = decide(&at("safe", "bypass_all"), "notifications", "notify", "standard", "Post a notification").unwrap_err();
        assert!(err.starts_with("CEILING:"), "{err}");
    }

    #[test]
    fn a_grade_off_the_ladder_is_refused_whatever_the_ceiling() {
        let err = decide(&at("dangerous", "bypass_all"), "weather", "set_location", "catastrophic", "").unwrap_err();
        assert!(err.starts_with("CEILING:") && err.contains("not a level this OS defines"), "{err}");
    }

    /// Map gap 4 of the surface SDK, and the defect of 21 September one door further in:
    /// `calendar.delete_event` is `sensitive` and says "It is not recoverable". The shell and the
    /// bridge asked about it in auto; the dispatch ran it, so `yos act` or a raw socket did too.
    #[test]
    fn what_its_own_description_says_cannot_be_undone_is_asked_about_on_every_door() {
        let delete = "Take an event off the calendar. It is not recoverable";
        let update = "Change an event's title, time or notes";

        assert!(decide(&at("sensitive", "auto"), "calendar", "update_event", "sensitive", update).is_ok());
        let err = decide(&at("sensitive", "auto"), "calendar", "delete_event", "sensitive", delete).unwrap_err();
        assert_eq!(
            err,
            "GRANT: calendar.delete_event is graded `sensitive` and its own description says it \
             cannot be undone, and this machine is in auto mode, which asks before anything that \
             cannot be undone — so it was not run. Ask the shell for approval first \
             (`request_approval` with this app, action and these exact arguments, poll \
             `approval_status`, then send the granted request_id as `grant` on app.act — `yos act` \
             does all of that for you), or have the person at the machine press Allow when the card \
             appears."
        );

        // Below the floor's grade too: a `standard` action that says so is asked about in ask.
        let err = decide(&at("sensitive", "ask"), "blender", "delete_object", "standard",
                         "Delete an object. Past that undo it is not recoverable.").unwrap_err();
        assert!(err.starts_with("GRANT:") && err.contains("cannot be undone"), "{err}");

        // Full bypass asks nobody, a grant answers it, and a `safe` read is never turned into a
        // card. Plain bypass asks, as the next test shows at length.
        assert!(decide(&at("sensitive", "bypass_all"), "calendar", "delete_event", "sensitive", delete).is_ok());
        assert!(decide(&at("sensitive", "auto"), "calendar", "delete_event", "sensitive", delete).is_err());
        let mut granted = at("sensitive", "auto");
        granted.granted = true;
        assert!(decide(&granted, "calendar", "delete_event", "sensitive", delete).is_ok());
        assert!(decide(&at("sensitive", "plan"), "files", "describe_trash", "safe",
                       "Lists what was deleted permanently").is_ok());
    }

    /// Bypass asks, as auto does, about what the app says cannot be undone (the browser's `commit`,
    /// a calendar delete); full bypass asks nothing, those included (28 Sept 2026, decision D).
    #[test]
    fn a_listed_action_that_asks_says_it_is_always_asked_unless_it_says_it_cannot_be_undone() {
        let said = "A sentence that says nothing about permanence.";
        for mode in ["auto"] {
            let err = decide(&at("dangerous", mode), "browser", "type", "standard", said).unwrap_err();
            assert!(err.contains("to allow on a card every time") && !err.contains("cannot be undone"), "{mode}: {err}");
        }
        let err = decide(&at("dangerous", "auto"), "browser", "type", "standard", "Type it. It cannot be undone.").unwrap_err();
        assert!(err.contains("cannot be undone"), "{err}");
        assert!(["Type it. It cannot be undone.", said].iter().all(|p| decide(&at("dangerous", "bypass_all"), "browser", "type", "standard", p).is_ok()));
    }

    #[test]
    fn auto_asks_before_what_cannot_be_undone_and_bypass_asks_nothing() {
        let delete = "Take an event off the calendar. It is not recoverable";
        let commit = "Press the button that completes the purchase. It cannot be undone";

        let err = decide(&at("dangerous", "auto"), "calendar", "delete_event", "sensitive", delete).unwrap_err();
        assert!(err.starts_with("GRANT:"), "{err}");
        assert!(err.contains("request_approval"), "a card is the way forward: {err}");
        assert!(decide(&at("dangerous", "auto"), "browser", "commit", "sensitive", commit).is_err());

        // Bypass asks nothing (#1687): what cannot be undone, the always-asked list and every grade run.
        for (app, action, purpose) in [("calendar", "delete_event", delete), ("browser", "commit", commit)] {
            assert!(decide(&at("dangerous", "bypass_all"), app, action, "sensitive", purpose).is_ok(), "{app}.{action}: Bypass asks nothing (decision D)");
            let mut granted = at("dangerous", "auto");
            granted.granted = true;
            assert!(decide(&granted, app, action, "sensitive", purpose).is_ok(), "a person's Allow answers it in auto");
        }

        // No session rule covers one in auto: the card never offers a rule for it.
        let ruled = Authority {
            ceiling: "dangerous".into(),
            mode: Mode { name: "auto".into(), session_rules: vec![("calendar".into(), "delete_event".into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
            granted: false,
            asks_above: None,
        };
        assert!(decide(&ruled, "calendar", "delete_event", "sensitive", delete).is_err());

        assert!(Mode::named("auto").asks_before_what_cannot_be_undone());
        assert!(!Mode::named("bypass_all").asks_before_what_cannot_be_undone());
        assert!(Mode::named("not-a-mode").asks_before_what_cannot_be_undone(), "an unknown name reads as ask");
        // The old `bypass` is Auto now, in the file and nowhere else: as a name it is no mode, so it reads as ask.
        assert_eq!(mode_from(r#"{"mode":"bypass","session_rules":[]}"#, 0).name, "auto");
    }

    /// Bypass ends when its file says it ends, even with no shell left to fold it back, and is
    /// never what it falls back to. Ending it clears the session rules wherever it lands (#1687).
    #[test]
    fn bypass_ends_on_time_and_never_falls_back_to_a_bypass() {
        let now = 1_000_000;
        let ruled = format!(
            r#"{{"mode":"bypass_all","previous":"auto","bypass_expires_unix":{},"session_rules":[{{"app":"terminal","action":"run"}}]}}"#,
            now + 60
        );
        assert_eq!(mode_from(&ruled, now).session_rules.len(), 1, "in force while the bypass is");
        let after = mode_from(&ruled, now + 60);
        assert_eq!(after.name, "auto");
        assert!(after.session_rules.is_empty(), "and gone once it has run out, back to auto too");
        assert!(mode_from(&ruled.replace("auto", "ask"), now + 60).session_rules.is_empty(), "and on a drop to ask");
        for name in TIME_BOXED {
            let live = format!(r#"{{"mode":"{name}","previous":"auto","bypass_expires_unix":{}}}"#, now + 60);
            assert_eq!(mode_from(&live, now).name, name);
            assert_eq!(mode_from(&live, now + 60).name, "auto", "{name} ended");
            for back_to in TIME_BOXED {
                let odd = format!(r#"{{"mode":"{name}","previous":"{back_to}","bypass_expires_unix":{now}}}"#);
                assert_eq!(mode_from(&odd, now).name, DEFAULT_MODE, "{name} fell back to {back_to}");
            }
        }
        assert!(is_bypass("bypass_all") && !is_bypass("bypass") && !is_bypass("auto"));
    }

    const RUN: &str = "Type a command line into the active shell and press Return. What it runs can do anything you can.";

    /// Pranab's decision of 29 September 2026: a command that can do anything asks once, and a
    /// session rule covers the rest. In ask, auto and plain bypass an open-ended action above
    /// `safe` asks — even a `standard` one on the socket floor — and the refusal says a session
    /// rule would answer it; with the rule, it runs.
    /// #1124 H1: an action that declares `ALWAYS_ASKS` runs only with a grant, in every mode but full
    /// bypass (#1357) and whatever session or standing rule is in force: the grant a Mind makes for itself is the
    /// person's, each time.
    #[test]
    fn an_always_asked_action_needs_a_grant_in_every_mode_but_full_bypass_and_no_rule_answers_it() {
        let said = yantrik_ipc_contracts::control_surface::Action::new("workshop_create", "Ask for a workshop.")
            .risk("sensitive")
            .always_asks()
            .description;
        assert!(always_asks(&said));
        for (mode, _) in MODES {
            for rules in [false, true] {
                let pair = vec![("app-shell".to_string(), "workshop_create".to_string())];
                let authority = |granted| Authority {
                    ceiling: "dangerous".into(),
                    mode: Mode {
                        name: mode.into(),
                        session_rules: if rules { pair.iter().map(|(a, x)| (a.clone(), x.clone(), String::new())).collect() } else { Vec::new() },
                        agent: String::new(),
                        standing_rules: if rules { pair.clone() } else { Vec::new() },
                    },
                    granted,
                    asks_above: None,
                };
                let asked = decide(&authority(false), "app-shell", "workshop_create", "sensitive", &said);
                assert_eq!(asked.is_ok(), mode == "bypass_all", "{mode} rules={rules}: full bypass asks nothing, the rest GRANT: {asked:?}");
                assert!(decide(&authority(true), "app-shell", "workshop_create", "sensitive", &said).is_ok(), "{mode}: a grant answers it");
            }
        }
        // A read that happens to say so is still a read.
        let open = Authority { ceiling: "dangerous".into(), mode: Mode::named("bypass_all"), granted: false, asks_above: None };
        assert!(decide(&open, "x", "y", "safe", &said).is_ok());
    }

    #[test]
    fn an_open_ended_action_asks_once_and_a_session_rule_covers_it() {
        for mode in ["ask", "auto"] {
            for graded in ["standard", "sensitive"] {
                let err = decide(&at("sensitive", mode), "terminal", "run", graded, RUN).unwrap_err();
                assert!(err.starts_with(&format!("GRANT: terminal.run is graded `{graded}`")), "{mode}: {err}");
                assert!(err.contains("what it runs can do anything you can"), "{mode}: {err}");
                assert!(err.contains(&format!("{mode} mode, which asks once before running anything like that")), "{err}");
                assert!(err.contains("Allowed for this session from the card"), "{mode}: the way out is named: {err}");
                let ruled = Authority {
                    ceiling: "sensitive".into(),
                    mode: Mode { name: mode.into(), session_rules: vec![("terminal".into(), "run".into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
                    granted: false,
                    asks_above: None,
                };
                assert!(decide(&ruled, "terminal", "run", graded, RUN).is_ok(), "{mode}/{graded}: the rule covers it");
            }
        }
        // A read is a read, whatever it declares; full bypass asks nothing; plan refuses it.
        assert!(decide(&at("sensitive", "ask"), "terminal", "read", "safe", RUN).is_ok());
        assert!(["bypass_all"].iter().all(|m| decide(&at("sensitive", m), "terminal", "run", "sensitive", RUN).is_ok()));
        let err = decide(&at("sensitive", "plan"), "terminal", "run", "standard", RUN).unwrap_err();
        assert!(err.contains("plan mode, which raises no card for that"), "{err}");
        // A `dangerous` one runs in a bypass (#1353); in auto it asks, with no standing yes offered.
        assert!(decide(&at("dangerous", "bypass_all"), "blender", "run_python", "dangerous", RUN).is_ok());
        assert!(!decide(&at("dangerous", "auto"), "blender", "run_python", "dangerous", RUN).unwrap_err().contains("for this session"));
        // And the ceiling outranks it like everything else.
        assert!(decide(&at("standard", "bypass_all"), "terminal", "run", "sensitive", RUN).unwrap_err().starts_with("CEILING:"));
        assert!(open_ended(RUN) && open_ended(&RUN.to_uppercase()) && !open_ended("Run it"));
        assert!(Mode::named("auto").asks_before_open_ended() && !Mode::named("bypass_all").asks_before_open_ended());
    }

    /// A window's rules are looked up under the name its grants are spent as (`decide_as`): a rule
    /// made from the card for `terminal#2` is honoured by window 2 only, and a rule for the
    /// person's `terminal` by no Mind window — session rules and the administrator's standing rules alike.
    #[test]
    fn a_window_rule_is_honoured_by_that_window_only() {
        const RUN: &str = "Run a command. What it runs can do anything you can.";
        let session = |app: &str| Authority {
            ceiling: "sensitive".into(),
            mode: Mode { name: "ask".into(), session_rules: vec![(app.into(), "run".into(), "mind".into())], agent: "mind".into(), standing_rules: Vec::new() },
            granted: false,
            asks_above: None,
        };
        let standing = |app: &str| Authority {
            ceiling: "sensitive".into(),
            mode: Mode { name: "auto".into(), session_rules: Vec::new(), agent: "mind".into(), standing_rules: vec![(app.into(), "run".into())] },
            granted: false,
            asks_above: None,
        };
        for (kind, make) in [("session", &session as &dyn Fn(&str) -> Authority), ("standing", &standing)] {
            let ok = |a: &Authority, serving: &str| decide_as(a, "terminal", serving, "run", "sensitive", RUN).is_ok();
            assert!(ok(&make("terminal#2"), "terminal#2"), "{kind}: window 2 honours its own rule");
            assert!(!ok(&make("terminal#2"), "terminal#3"), "{kind}: window 3 does not");
            assert!(!ok(&make("terminal#2"), "terminal"), "{kind}: the person's Terminal does not");
            assert!(!ok(&make("terminal"), "terminal#2"), "{kind}: a rule for the person's terminal is not honoured by window 2");
            assert!(ok(&make("terminal"), "terminal"), "{kind}: and still is by the plain app");
            // `decide` is `decide_as` with the app's own name.
            assert!(decide(&make("terminal"), "terminal", "run", "sensitive", RUN).is_ok(), "{kind}");
            // The grade rules still read the app: a refusal for the ceiling names the app.
            let low = Authority { ceiling: "standard".into(), ..make("terminal#2") };
            assert!(decide_as(&low, "terminal", "terminal#2", "run", "sensitive", RUN).unwrap_err().starts_with("CEILING:"), "{kind}");
        }
    }

    /// Where an action is both, cannot-be-undone wins: it asks every time, the refusal names the
    /// irreversible reason, and no session rule answers it.
    #[test]
    fn what_cannot_be_undone_wins_over_open_ended() {
        let both = "Run a script, then delete it and everything it wrote. It cannot be undone. What it runs can do anything you can.";
        let ruled = Authority {
            ceiling: "dangerous".into(),
            mode: Mode { name: "auto".into(), session_rules: vec![("terminal".into(), "run_and_clean".into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
            granted: false,
            asks_above: None,
        };
        let err = decide(&ruled, "terminal", "run_and_clean", "sensitive", both).unwrap_err();
        assert!(err.contains("its own description says it cannot be undone"), "{err}");
        assert!(!err.contains("for this session"), "{err}");
        assert!(decide(&at("dangerous", "bypass_all"), "terminal", "run_and_clean", "sensitive", both).is_ok());
    }

    /// The phone's hold is unchanged: a held call asks, and no desk rule for an open-ended action
    /// answers it.
    #[test]
    fn a_held_call_asks_about_an_open_ended_action_whatever_the_rule() {
        let held = Authority {
            ceiling: "dangerous".into(),
            mode: Mode { name: "auto".into(), session_rules: vec![("terminal".into(), "run".into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
            granted: false,
            asks_above: Some(ApprovalHold::Phone(0)),
        };
        let err = decide(&held, "terminal", "run", "sensitive", RUN).unwrap_err();
        assert!(err.contains("person's phone"), "{err}");
    }

    #[test]
    fn a_session_rule_never_covers_what_cannot_be_undone_nor_anything_in_plan() {
        let delete = "Take an event off the calendar. It is not recoverable";
        let with_rule = |mode: &str, action: &str| Authority {
            ceiling: "dangerous".into(),
            mode: Mode { name: mode.into(), session_rules: vec![("calendar".into(), action.into(), String::new())], agent: String::new(), standing_rules: Vec::new() },
            granted: false,
            asks_above: None,
        };
        assert!(decide(&with_rule("ask", "update_event"), "calendar", "update_event", "sensitive", "Move it").is_ok());
        let err = decide(&with_rule("ask", "delete_event"), "calendar", "delete_event", "sensitive", delete).unwrap_err();
        assert!(err.contains("cannot be undone"), "the rule did not cover it and the refusal says why: {err}");
        let err = decide(&with_rule("plan", "update_event"), "calendar", "update_event", "sensitive", "Move it").unwrap_err();
        assert!(err.starts_with("GRANT:") && err.contains("plan mode"), "{err}");
    }

    #[test]
    fn the_phrases_are_read_the_way_the_shell_and_the_bridge_read_them() {
        assert!(unrecoverable("Take an event off the calendar. It is not recoverable"));
        assert!(unrecoverable("THIS CANNOT BE UNDONE"));
        assert!(unrecoverable("there is no undo to argue with"));
        assert!(!unrecoverable("Move a file or folder to recoverable Trash"));
        assert!(!unrecoverable(""));
        assert_eq!(UNRECOVERABLE_PHRASES.len(), 7);
    }

    #[test]
    fn a_cap_is_compared_on_this_ladder() {
        assert_eq!(permits("standard", "safe"), Some(true));
        assert_eq!(permits("standard", "dangerous"), Some(false));
        assert_eq!(permits("nonsense", "sensitive"), Some(true), "an unreadable cap is the default, sensitive");
        assert_eq!(permits("nonsense", "dangerous"), Some(false));
        assert_eq!(permits("dangerous", "spicy"), None, "a grade off the ladder is never within anything");
    }

    /// #154, item 2: a grant was spent and then the ceiling refused the act, so the person's
    /// Allow was used up on something that never ran. The ceiling comes first now; the same
    /// grant, offered again once the ceiling allows the act, still holds.
    #[test]
    fn a_grant_is_not_spent_on_an_act_the_ceiling_refuses() {
        spend_through_a_stand_in_shell();
        let args = serde_json::json!({"pid": 42});

        let mut tight = at("sensitive", "ask");
        let err = permit(&mut tight, "system-monitor", "kill_process", "dangerous", KILL, &args, Some("ok-154"), None)
            .unwrap_err();
        assert!(err.starts_with("CEILING:"), "the ceiling's refusal, not the grant's: {err}");
        assert!(!tight.granted);

        let mut raised = at("dangerous", "ask");
        permit(&mut raised, "system-monitor", "kill_process", "dangerous", KILL, &args, Some("ok-154"), None)
            .expect("the grant was left unspent by the refusal, so it holds now");
        assert!(raised.granted);

        let err = permit(&mut at("dangerous", "ask"), "system-monitor", "kill_process", "dangerous", KILL, &args, Some("ok-154"), None)
            .unwrap_err();
        assert!(err.starts_with("GRANT:") && err.contains("already used"), "and holds once: {err}");
    }

    #[test]
    fn a_grant_that_does_not_hold_ends_the_call_in_the_shells_words() {
        spend_through_a_stand_in_shell();
        let err = permit(&mut at("dangerous", "bypass_all"), "system-monitor", "kill_process", "dangerous", KILL,
                         &serde_json::json!({"pid": 42}), Some("made-up"), None)
            .unwrap_err();
        assert!(err.starts_with("GRANT: `made-up` does not authorise system-monitor.kill_process"), "{err}");
        assert!(err.contains("no approval request"), "{err}");
    }

    #[test]
    fn a_grant_rides_on_the_call_as_text_and_an_empty_one_is_none() {
        assert_eq!(grant_of(&serde_json::json!({"grant": " appr-7 "})), Some("appr-7".into()));
        assert_eq!(grant_of(&serde_json::json!({"grant": ""})), None);
        assert_eq!(grant_of(&serde_json::json!({"grant": 7})), None);
        assert_eq!(grant_of(&serde_json::json!({})), None);
    }

    /// A token among the arguments is taken out before a grant is spent against them: the shell
    /// is handed the arguments alone, and the token beside them is what the call carries.
    #[test]
    fn a_grant_is_spent_against_the_arguments_without_an_agent_token() {
        spend_through_a_stand_in_shell();
        let params = serde_json::json!({
            "action": "kill_process",
            "args": { "pid": 42, "agent_token": "smuggled" },
            "agent_token": "tok-1",
            "grant": "ok-token",
        });
        let mut args = params["args"].clone();
        assert_eq!(agent_token_of(&params, &mut args).as_deref(), Some("tok-1"));
        assert_eq!(args, serde_json::json!({"pid": 42}));
        let mut authority = at("dangerous", "ask");
        permit(&mut authority, "system-monitor", "kill_process", "dangerous", KILL, &args, grant_of(&params).as_deref(), None)
            .expect("bound to {\"pid\": 42}, which is what the shell was handed");
        assert!(authority.granted);
    }

    /// #182: the spend an app forwards says who is spending — the token beside `args`, where it
    /// rode on the call it arrived in, and the pid the kernel stamped on that call among the
    /// arguments, because the peer of the forwarded call is the app and the shell checks a token
    /// against the process tree it was issued into. A spend for a caller that runs as no agent
    /// keeps the shape it always had: nothing to say.
    #[test]
    fn a_forwarded_spend_names_the_agent_it_is_spending_for() {
        let args = serde_json::json!({"pid": 42});
        let plain = spend_params("appr-1", "system-monitor", "kill_process", &args, None);
        assert_eq!(plain, serde_json::json!({
            "action": "consume_approval",
            "args": { "request_id": "appr-1", "app": "system-monitor", "action": "kill_process",
                      "args_json": args },
        }));

        let caller = CallingAgent { token: "tok-b".into(), pid: Some(4242) };
        let forwarded = spend_params("appr-1", "system-monitor", "kill_process", &args, Some(&caller));
        assert_eq!(forwarded[AGENT_TOKEN], "tok-b", "the token beside `args`, where it always rides");
        assert_eq!(forwarded["args"]["caller_pid"], 4242);
        assert_eq!(forwarded["args"]["args_json"], args, "the grant's arguments are untouched");
        assert!(forwarded["args"].get(AGENT_TOKEN).is_none(), "no token among the arguments");

        // A token whose call arrived with no process the kernel could name is forwarded without a
        // pid, and the shell's resolver refuses it as it always has — never spent as no-agent.
        let pidless = spend_params("appr-1", "system-monitor", "kill_process", &args,
                                   Some(&CallingAgent { token: "tok-b".into(), pid: None }));
        assert_eq!(pidless[AGENT_TOKEN], "tok-b");
        assert!(pidless["args"].get("caller_pid").is_none());
    }

    #[test]
    fn the_mode_file_sits_beside_the_settings_file() {
        assert_eq!(mode_path().parent(), settings_path().parent());
        assert!(mode_path().ends_with(MODE_FILE));
    }

    /// #154, item 1: a shell that died in bypass — or with "allow for this session" rules —
    /// left its last mode in the file, and nothing rewrote it until the next shell start. The
    /// file names the shell that wrote it, and a name that is not running reads as `ask`.
    #[test]
    fn a_mode_file_that_names_a_dead_shell_reads_as_ask() {
        // The dead pid is deterministic, not a guess at the process table: a child that has
        // been waited is gone from /proc, and if the kernel hands the pid out again, the start
        // time recorded here belongs to the child that was reaped, so the pair still names
        // nothing alive. Nothing sleeps and nothing races.
        let mut child = std::process::Command::new("true").spawn().expect("a child to reap");
        let started = proc_start_ticks(child.id()).expect("a running child has a start time");
        child.wait().expect("the child can be waited");
        let boot = boot_id().expect("this machine has booted");

        let dead = serde_json::json!({
            "mode": "bypass_all",
            "previous": "auto",
            "bypass_expires_unix": null,
            "shell_pid": child.id(),
            "shell_start_ticks": started,
            "boot_id": boot,
            "session_rules": [{"app": "calendar", "action": "delete_event"}],
        });
        let read = mode_from(&dead.to_string(), 0);
        assert_eq!(read.name, DEFAULT_MODE, "a dead shell's bypass is not in force");
        assert!(read.session_rules.is_empty(), "and its session rules died with it");

        // A live pid is not enough on its own: this process's own pid under a start time that
        // is not the kernel's — what a reused pid would look like — also reads as `ask`.
        let pid = std::process::id();
        let real = proc_start_ticks(pid).expect("this test is itself running");
        let reused = serde_json::json!({"mode": "auto", "shell_pid": pid,
                                        "shell_start_ticks": real + 1, "boot_id": boot});
        assert_eq!(mode_from(&reused.to_string(), 0).name, DEFAULT_MODE);

        // A live shell's own identity is honoured, and half an identity — a pid with no start
        // time to check it against — names no process anybody can find alive.
        let alive = serde_json::json!({"mode": "auto", "shell_pid": pid,
                                       "shell_start_ticks": real, "boot_id": boot});
        assert_eq!(mode_from(&alive.to_string(), 0).name, "auto");
        let half = serde_json::json!({"mode": "auto", "shell_pid": pid});
        assert_eq!(mode_from(&half.to_string(), 0).name, DEFAULT_MODE);

        // A file that names no shell at all reads the way it always has.
        assert_eq!(mode_from(r#"{"mode":"auto"}"#, 0).name, "auto");
    }

    /// #333, item 1: the identity used to be the pid and start time alone, and the file
    /// outlives a reboot on disk — in theory a new process could come up under the same pair
    /// and resurrect the mode a dead shell left behind. The boot id in the file is the part no
    /// reboot leaves standing: the kernel picks a fresh one every boot.
    #[test]
    fn an_identity_from_another_boot_reads_as_ask() {
        let pid = std::process::id();
        let start = proc_start_ticks(pid).expect("this test is itself running");
        let boot = boot_id().expect("this machine has booted");

        // The whole identity, recorded in this boot, is honoured.
        let alive = serde_json::json!({"mode": "bypass_all", "shell_pid": pid,
                                       "shell_start_ticks": start, "boot_id": boot});
        assert_eq!(mode_from(&alive.to_string(), 0).name, "bypass_all");

        // The same pid under the same start time, recorded in a boot that has ended: what the
        // file left on disk across a reboot would look like if the kernel handed the pair out
        // again.
        let stale_boot = serde_json::json!({"mode": "bypass_all", "shell_pid": pid,
                                            "shell_start_ticks": start,
                                            "boot_id": "00000000-0000-0000-0000-000000000000"});
        assert_eq!(mode_from(&stale_boot.to_string(), 0).name, DEFAULT_MODE);

        // A file from before the boot id existed names a live pid under a live start time and
        // nothing to tie the pair to this boot: two thirds of an identity fails closed like
        // half of one.
        let pre_upgrade = serde_json::json!({"mode": "bypass_all", "shell_pid": pid,
                                             "shell_start_ticks": start});
        assert_eq!(mode_from(&pre_upgrade.to_string(), 0).name, DEFAULT_MODE);

        // And a boot id on its own is no identity at all.
        let lonely = serde_json::json!({"mode": "bypass_all", "boot_id": boot});
        assert_eq!(mode_from(&lonely.to_string(), 0).name, DEFAULT_MODE);
    }

    /// #333, item 2: a child that has exited but not been reaped keeps its pid and its start
    /// time in /proc — as a zombie. An identity checked against the pair alone would call the
    /// shell behind them alive; the state character says it is not.
    #[test]
    fn a_shell_that_is_a_zombie_is_not_alive_either() {
        let mut child = std::process::Command::new("true").spawn().expect("a child to exit");
        let pid = child.id();
        // Wait for the state the assertion needs — the child a zombie, unreaped — not for a
        // fixed time.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let zombied = loop {
            if proc_stat(pid).map(|(state, _)| state) == Some('Z') {
                break true;
            }
            if std::time::Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let started = proc_start_ticks(pid).expect("a zombie keeps its start time");
        let doc = serde_json::json!({
            "mode": "bypass_all", "shell_pid": pid, "shell_start_ticks": started,
            "boot_id": boot_id().expect("this machine has booted"),
        });
        // Read while the zombie is still unreaped: the pid and start time are both in /proc
        // and both match the file, so only the state stands between this and `bypass`.
        let read = mode_from(&doc.to_string(), 0).name;
        child.wait().expect("the zombie can be reaped");
        assert!(zombied, "the child never reached the zombie state");
        assert_eq!(read, DEFAULT_MODE, "a zombie's bypass died with it");
    }

    // ── The vectors every other implementation replays ─────────────────
    //
    // `deploy/yantrik-os/surface-vectors.json` is this module's decision written out for every
    // combination of grade, ceiling, mode, session rule, grant and recoverability, with the
    // sentence it refuses in. The Blender addon, the MCP bridge and the shell's own mode table
    // replay it in their tests, so a copy that drifts fails its own build — and this test fails
    // when the file is not what `decide` produces, so the file cannot drift either.

    use yantrik_ipc_contracts::control_surface::{act_json, describe_json, Action, Param, View};

    /// The action a vector is about, so an id reads like something a person could check on a
    /// real machine. The pair is cosmetic to `decide`; the description is not. The fourth — an
    /// action that says both — is the case where cannot-be-undone must win.
    fn subject(unrecoverable: bool, open: bool) -> (&'static str, &'static str, &'static str) {
        match (unrecoverable, open) {
            (false, false) => ("calendar", "update_event", "Change an event's title, time or notes"),
            (true, false) => ("calendar", "delete_event", "Take an event off the calendar. It is not recoverable"),
            (false, true) => (
                "terminal",
                "run",
                "Type a command line into the active shell and press Return. What it runs can do anything you can.",
            ),
            (true, true) => (
                "terminal",
                "run_and_clean",
                "Run a script, then delete it and everything it wrote. It cannot be undone. What it runs can do anything you can.",
            ),
        }
    }

    /// What a door that raises cards — the shell's `request_approval`, the MCP bridge — does
    /// with the same inputs, which do not include a grant (the card is how one is made).
    ///
    /// Derived from the dispatch's answer without a grant, and that derivation is the claim the
    /// spec makes: a door asks exactly when the dispatch would refuse for want of a grant, and
    /// refuses when the dispatch refuses on the ceiling — or when the machine is in plan mode,
    /// where a door refuses everything above `safe` while the dispatch still runs `standard`
    /// (`SOCKET_FLOOR`). The shell's `Modes::decide` and the bridge's `decide` are held to it.
    fn door(without_grant: &Result<(), String>, mode: &str, graded: &str) -> &'static str {
        match without_grant {
            Err(why) if why.starts_with("CEILING:") => "refuse",
            _ if mode == "plan" && grade(graded) != Some(0) => "refuse",
            Err(_) => "ask",
            Ok(()) => "run",
        }
    }

    fn decision_vectors() -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        for (mode, _) in MODES {
            // The fifth is not a grade: `None` is not `safe`, and the case most likely to be got
            // wrong twice.
            for graded in ["safe", "standard", "sensitive", "dangerous", "spicy"] {
                for ceiling in LADDER {
                    for (cannot_undo, open) in [(false, false), (true, false), (false, true), (true, true)] {
                        let (app, action, purpose) = subject(cannot_undo, open);
                        for session_rule in [false, true] {
                            for granted in [false, true] {
                                let rules = if session_rule {
                                    vec![(app.to_string(), action.to_string(), String::new())]
                                } else {
                                    Vec::new()
                                };
                                let authority = |granted| Authority {
                                    ceiling: ceiling.to_string(),
                                    mode: Mode { name: mode.to_string(), session_rules: rules.clone(), agent: String::new(), standing_rules: Vec::new() },
                                    granted,
                                    asks_above: None,
                                };
                                let decided = decide(&authority(granted), app, action, graded, purpose);
                                let without = decide(&authority(false), app, action, graded, purpose);
                                let door = door(&without, mode, graded);
                                let (outcome, refusal) = match &decided {
                                    Ok(()) => ("allow", serde_json::Value::Null),
                                    Err(why) => (
                                        if why.starts_with("CEILING:") { "CEILING" } else { "GRANT" },
                                        serde_json::Value::String(why.clone()),
                                    ),
                                };
                                let mut vector = serde_json::json!({
                                    "id": format!(
                                        "{mode}/{graded}/ceiling={ceiling}/unrecoverable={cannot_undo}/open_ended={open}/rule={session_rule}/grant={granted}"
                                    ),
                                    "app": app,
                                    "action": action,
                                    "purpose": purpose,
                                    "grade": graded,
                                    "ceiling": ceiling,
                                    "mode": mode,
                                    "session_rule": session_rule,
                                    "grant": granted,
                                    "unrecoverable": unrecoverable(purpose),
                                    "open_ended": open_ended(purpose),
                                    "outcome": outcome,
                                    "refusal": refusal,
                                    "door": door,
                                });
                                if without.is_ok() && door == "refuse" {
                                    vector["note"] = "socket floor: the dispatch runs `standard` in plan mode; a door that raises cards refuses it".into();
                                }
                                out.push(vector);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn purpose_vectors() -> Vec<serde_json::Value> {
        [
            "Take an event off the calendar. It is not recoverable",
            "Type a command line into the active shell and press Return. What it runs can do anything you can.",
            "Move a file or folder to recoverable Trash",
            "Throw the current scene away and start an empty one. Anything unsaved in it is lost, and in a background Blender there is no undo to argue with.",
            "Erase the disk. This CANNOT BE UNDONE.",
            "Remove the saved network permanently",
            "An irreversible change",
            "It can't be undone",
            "Keeps a permanent record of what ran",
            "Undo is one click away",
            "",
        ]
        .into_iter()
        .map(|p| serde_json::json!({ "purpose": p, "unrecoverable": unrecoverable(p), "open_ended": open_ended(p) }))
        .collect()
    }

    fn revision_vectors() -> Vec<serde_json::Value> {
        let views = [
            View::new(""),
            View::new("Blender — \"monkey.blend\", 3 objects, Cycles 1920x1080").state(serde_json::json!({
                "scene": "Scene", "file": "/tmp/monkey.blend", "unsaved": false,
                "objects": [{"name": "Suzanne", "type": "MESH", "location": [0.0, 0.0, 0.0], "dimensions": [2.0, 2.0, 2.0]}],
                "objects_total": 3, "camera": {"name": "Camera", "location": [4.0, -4.0, 3.0]},
                "render": {"engine": "cycles", "resolution": "1920x1080", "samples": 32, "output": "/tmp/monkey.png"},
                "last_render": null, "notice": "", "background": true
            })),
            View::new("Notes — “Kernel asks”, 412 words, unsaved")
                .with("title", "Kernel asks")
                .with("words", 412)
                .with("unsaved", true)
                .with("tags", serde_json::json!(["ünïcødé", "🙂", "a/b"])),
            View::new("keys are sorted, not kept in the order they were added")
                .with("zebra", 1)
                .with("apple", serde_json::json!({"y": null, "b": [3, 2, 1]}))
                .with("Mango", "capitals sort before lowercase"),
            View::new("tab\there, a newline\nand a \"quote\"")
                .with("backslash", "\\")
                .with("control", "\u{1}\u{1f}")
                .with("quote", "\"quoted\""),
            View::new("numbers")
                .with("int", 42)
                .with("negative", -7)
                .with("past_2_53", 9_007_199_254_740_993_u64)
                .with("float", 21.5)
                .with("zero_float", 0.0)
                .with("small", 0.001),
        ];
        views
            .iter()
            .map(|v| serde_json::json!({ "summary": v.summary, "state": v.state, "revision": v.revision() }))
            .collect()
    }

    /// Floats whose shortest rendering differs between `serde_json` and a naive port (Python's
    /// `json.dumps` writes `1e-05` and `1e+16`). Normative — a port renders them as `serde_json`
    /// does or its revisions disagree — and kept apart because the ports written so far do not.
    fn float_edge_vectors() -> Vec<serde_json::Value> {
        [0.00001_f64, 1.5e-7, 1e16, 1.25e21, 0.0001]
            .into_iter()
            .map(|x| {
                let view = View::new("float").with("x", x);
                serde_json::json!({
                    "summary": view.summary,
                    "state": view.state,
                    "rendered": view.state.to_string(),
                    "revision": view.revision(),
                })
            })
            .collect()
    }

    /// One envelope of each kind, as the Rust builders make them, so the JSON Schemas beside the
    /// spec are checked against what the code actually sends (`yos-selftest.py` validates these).
    fn envelopes() -> serde_json::Value {
        let view = View::new("Weather — 21°C in Dallas").with("temp", 21);
        let actions = [
            Action::new("refresh", "Fetch the weather again").risk("safe"),
            Action::new("set_location", "Show the weather somewhere else")
                .arg(Param::number("lat").describe("Latitude"))
                .arg(Param::number("lon").describe("Longitude"))
                .arg(Param::text("label").optional())
                .defers(),
        ];
        serde_json::json!({
            "describe": describe_json("weather", &view, &actions),
            "act": act_json("weather", "app-weather#1", false, serde_json::json!({"refreshing": true}), &view),
        })
    }

    fn vectors_document() -> String {
        let decisions = decision_vectors();
        let lines = |list: &[serde_json::Value]| -> String {
            list.iter()
                .map(|v| format!("    {}", serde_json::to_string(v).expect("plain json")))
                .collect::<Vec<_>>()
                .join(",\n")
        };
        let header = serde_json::json!({
            "_": [
                "Generated. Do not hand-edit: YANTRIK_WRITE_VECTORS=1 cargo test -p yantrik-ipc-transport --lib surface_vectors_write",
                "",
                "The surface protocol's policy, written out from yantrik_ipc_transport::gate::decide (docs/surface-protocol.md).",
                "Every implementation of the decision replays `decide`: the Blender addon's port and the SDKs replay",
                "`outcome` and `refusal` to the byte; the shell's mind_mode::Modes::decide and the MCP bridge's decide",
                "replay `door`. crates/yantrik-ipc-transport/src/gate.rs fails when this file is not what the code decides.",
                "",
                "Inputs: grade (spicy is not a grade), ceiling (tool_permission), mode, session_rule (a rule for this very",
                "app.action), grant (a grant was attached and the shell spent it), purpose and unrecoverable (the action's",
                "own published description, and what gate::unrecoverable reads in it), open_ended (what gate::open_ended",
                "reads in it: the `open_ended` sentence below, which Action::open_ended appends to a description).",
                "outcome: allow | CEILING | GRANT, and refusal is the exact sentence (null when allowed).",
                "door: run | ask | refuse — what a door that raises cards does with the same inputs, which never include",
                "a grant. It differs from the dispatch only where a vector carries `note` (the socket floor in plan). always_asked: the always-asked rule's inputs; bypass_all asks nothing (decision D)."
            ],
            "protocol": yantrik_ipc_contracts::control_surface::PROTOCOL,
            "ladder": LADDER,
            "modes": MODES.iter().map(|(m, top)| serde_json::json!([m, top])).collect::<Vec<_>>(),
            "socket_floor": SOCKET_FLOOR,
            "phrases": UNRECOVERABLE_PHRASES,
            "open_ended": OPEN_ENDED,
        });
        let mut text = serde_json::to_string_pretty(&header).expect("plain json");
        // Reopen the object: drop its closing brace and the newline before it, and carry on inside.
        text.truncate(text.trim_end().len() - 2);
        text.push_str(",\n  \"decide\": [\n");
        text.push_str(&lines(&decisions));
        text.push_str(&format!("\n  ],\n  \"always_asked\": [\n{}", lines(&crate::always_asked_vectors::vectors())));
        text.push_str("\n  ],\n  \"purposes\": [\n");
        text.push_str(&lines(&purpose_vectors()));
        text.push_str("\n  ],\n  \"revision\": [\n");
        text.push_str(&lines(&revision_vectors()));
        text.push_str("\n  ],\n  \"revision_float_edges\": [\n");
        text.push_str(&lines(&float_edge_vectors()));
        text.push_str("\n  ],\n  \"envelopes\": ");
        text.push_str(&serde_json::to_string(&envelopes()).expect("plain json"));
        text.push_str("\n}\n");
        text
    }

    fn vectors_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../deploy/yantrik-os/surface-vectors.json")
    }

    /// Write the vectors out. Gated, because a test that rewrites its own expectation is not a
    /// test — it is a way for a change to `decide` to pass CI by regenerating what it broke.
    ///
    /// ```sh
    /// YANTRIK_WRITE_VECTORS=1 cargo test -p yantrik-ipc-transport --lib surface_vectors_write
    /// ```
    #[test]
    fn surface_vectors_write() {
        if std::env::var("YANTRIK_WRITE_VECTORS").as_deref() != Ok("1") {
            return;
        }
        let path = vectors_path();
        std::fs::write(&path, vectors_document())
            .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        println!("wrote {} decision vectors to {}", decision_vectors().len(), path.display());
    }

    /// And the checked-in file is what the code produces today. Changing `decide` without
    /// regenerating fails here; regenerating without changing the ports fails in theirs.
    #[test]
    fn surface_vectors_are_what_decide_produces() {
        let path = vectors_path();
        let checked_in = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "cannot read {}: {e}\n\nGenerate it with:\n  YANTRIK_WRITE_VECTORS=1 cargo test \
                 -p yantrik-ipc-transport --lib surface_vectors_write",
                path.display()
            )
        });
        let produced = vectors_document();
        if checked_in == produced {
            return;
        }
        let old: serde_json::Value = serde_json::from_str(&checked_in).expect("the checked-in vectors are json");
        let new: serde_json::Value = serde_json::from_str(&produced).expect("the generator makes json");
        let empty = Vec::new();
        let old_v = old["decide"].as_array().unwrap_or(&empty);
        let mut moved: Vec<String> = Vec::new();
        for want in new["decide"].as_array().unwrap_or(&empty) {
            let id = want["id"].as_str().unwrap_or_default();
            match old_v.iter().find(|v| v["id"].as_str() == Some(id)) {
                Some(had) if had == want => {}
                Some(had) => moved.push(format!(
                    "{id}: was {} / {}, is now {} / {}",
                    had["outcome"], had["door"], want["outcome"], want["door"]
                )),
                None => moved.push(format!("{id}: new")),
            }
        }
        panic!(
            "deploy/yantrik-os/surface-vectors.json is not what gate::decide produces any more.\n{}\n\n\
             If the change is meant, regenerate it and make every port agree:\n  \
             YANTRIK_WRITE_VECTORS=1 cargo test -p yantrik-ipc-transport --lib surface_vectors_write\n  \
             python3 -m unittest discover -s tests/blender-core\n  \
             python3 deploy/yantrik-os/yos-mcp-selftest.py",
            if moved.is_empty() { "(every decision is the same; another section of the file changed)".to_string() } else { moved.join("\n") }
        );
    }

    /// The file covers what it says it covers: every outcome and every door occurs, and the
    /// recoverability axis changes an answer somewhere — a dimension that never changes anything
    /// is a column, not a test.
    #[test]
    fn surface_vectors_cover_every_outcome_and_every_axis() {
        let all = decision_vectors();
        assert_eq!(all.len(), MODES.len() * 5 * 4 * 4 * 2 * 2);
        // Auto and Bypass differ exactly where the app says an action cannot be undone, or runs
        // whatever it is given: Bypass asks nothing (#1687), Auto asks about those.
        let differ: Vec<_> = all
            .iter()
            .filter(|v| v["mode"] == "auto")
            .filter(|v| {
                let id = v["id"].as_str().unwrap().replacen("auto/", "bypass_all/", 1);
                all.iter().any(|w| w["id"] == id && (w["outcome"] != v["outcome"] || w["door"] != v["door"]))
            })
            .collect();
        assert!(!differ.is_empty());
        assert!(differ.iter().all(|v| v["unrecoverable"] == true || v["open_ended"] == true || v["grade"] == "dangerous" || v["always_asks"] == true), "{differ:?}");
        for outcome in ["allow", "CEILING", "GRANT"] {
            assert!(all.iter().any(|v| v["outcome"] == outcome), "{outcome}");
        }
        for door in ["run", "ask", "refuse"] {
            assert!(all.iter().any(|v| v["door"] == door), "{door}");
        }
        let flips = all.iter().filter(|v| v["unrecoverable"] == true && v["outcome"] == "GRANT").filter(|v| {
            let id = v["id"].as_str().unwrap().replace("unrecoverable=true", "unrecoverable=false");
            all.iter().any(|w| w["id"] == id && w["outcome"] == "allow")
        }).count();
        assert!(flips > 0, "the app's own sentence changes the answer somewhere");

        // The open-ended axis is a real one too, and it is the one a session rule answers: in
        // ask and auto an open-ended action above `safe` is a GRANT without a rule and runs with
        // one (Bypass runs it, #1353) — and where it ALSO cannot be undone, the rule answers nothing.
        let find = |id: String| all.iter().find(|v| v["id"] == id).unwrap_or_else(|| panic!("{id}"));
        for mode in ["ask", "auto"] {
            for graded in ["standard", "sensitive"] {
                let at = |undo: bool, rule: bool| {
                    find(format!("{mode}/{graded}/ceiling=sensitive/unrecoverable={undo}/open_ended=true/rule={rule}/grant=false"))
                };
                assert_eq!(at(false, false)["outcome"], "GRANT", "{mode}/{graded}");
                assert_eq!(at(false, false)["door"], "ask", "{mode}/{graded}");
                assert_eq!(at(false, true)["outcome"], "allow", "{mode}/{graded}: the rule covers it");
                assert_eq!(at(true, true)["outcome"], "GRANT", "{mode}/{graded}: cannot-be-undone wins");
            }
        }
        let full = find("bypass_all/sensitive/ceiling=sensitive/unrecoverable=false/open_ended=true/rule=false/grant=false".into());
        assert_eq!(full["outcome"], "allow", "full bypass runs it unasked");
        let plan = find("plan/standard/ceiling=sensitive/unrecoverable=false/open_ended=true/rule=true/grant=false".into());
        assert_eq!((plan["outcome"].as_str(), plan["door"].as_str()), (Some("GRANT"), Some("refuse")), "plan refuses it, rule or not");
    }

    #[test]
    fn hearing_without_a_press_needs_a_grant_at_dispatch_even_in_bypass() {
        for action in ["send", "change", "delete"] {
            let mut a = at("dangerous", BYPASS);
            a.mode.session_rules.push(("mail".into(), action.into(), "test:main".into()));
            a.mode.standing_rules.push(("mail".into(), action.into()));
            let mut sender = crate::reach::Held { tokened: true, agent: Some("test:main".into()), ..Default::default() };
            a.held_by(&sender);
            assert!(decide(&a, "mail", action, "sensitive", "").is_ok());
            sender.origin = Some(Origin::Heard);
            a.held_by(&sender);
            assert!(decide(&a, "mail", action, "sensitive", "").is_err());
            assert!(decide(&a, "mail", "list", "safe", "").is_ok());
            a.granted = true;
            assert!(decide(&a, "mail", action, "sensitive", "").is_ok());
        }
    }

    /// From a phone only a declared read runs, in every mode: no grant, no rule and no full bypass
    /// makes more of it, and the refusal asks for no card.
    #[test]
    fn a_call_asked_from_a_phone_reads_and_does_nothing_else() {
        use ActionKind::*;
        for mode in ["ask", "auto", BYPASS] {
            let mut a = at("dangerous", mode);
            a.mode.session_rules.push(("mail".into(), "send".into(), "test:main".into()));
            a.granted = true;
            a.held_by(&crate::reach::Held { tokened: true, agent: Some("test:main".into()), origin: Some(Origin::Phone), ..Default::default() });
            let as_kind = |kind: Option<ActionKind>, action: &str, grade: &str| decide(&a.for_action("mail", action, kind), "mail", action, grade, "");
            assert!(as_kind(Some(Read), "list", "safe").is_ok(), "{mode}");
            for (kind, grade) in [(Some(Make), "safe"), (Some(Change), "standard"), (Some(Send), "sensitive"), (Some(Delete), "sensitive"), (None, "safe")] {
                let err = as_kind(kind, "send", grade).unwrap_err();
                assert!(err.starts_with("PHONE: ") && !err.contains("request_approval"), "{mode} {kind:?}: {err}");
            }
            assert!(decide(&a, "shell", "taint_mark", "safe", "").is_ok());
            assert!(decide(&a, "mail", "taint_mark", "safe", "").is_err(), "the shell's own, and nobody else's");
        }
    }

    /// The list names actions as their apps do: each is there, and declared a read.
    #[test]
    fn what_is_no_read_from_a_phone_is_named_as_its_app_names_it() {
        let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
        fn sources(dir: &std::path::Path, into: &mut String) {
            for entry in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
                if entry.is_dir() && entry.file_name().is_some_and(|n| n != "tests") {
                    sources(&entry, into);
                } else if entry.extension().is_some_and(|e| e == "rs") {
                    into.extend(std::fs::read_to_string(&entry).unwrap().split_whitespace());
                }
            }
        }
        for (app, actions) in NOT_FROM_A_PHONE {
            let mut text = String::new();
            sources(&apps.join(app).join("src"), &mut text);
            for action in *actions {
                let declared = ["Action::new(", "act("].iter().find_map(|make| text.split_once(&format!("{make}\"{action}\",")));
                let (_, rest) = declared.unwrap_or_else(|| panic!("{app} has no action `{action}`"));
                let until = rest.find("|a|").into_iter().chain(rest.find("|_|")).min().unwrap_or(rest.len());
                assert!(rest[..until].contains(".kind(ActionKind::Read)"), "{app}.{action} is not declared a read, so it needs no place on the list");
                assert!(!reads_for_a_phone(app, action, Some(ActionKind::Read)));
            }
        }
        for app in NO_APP_FOR_A_PHONE {
            assert!(apps.join(app).join("src").is_dir(), "{app} is an app");
        }
        for action in ["open_message", "open_message_id", "select_folder", "a_read_of_tomorrow"] {
            assert!(!reads_for_a_phone("email", action, Some(ActionKind::Read)) && !reads_for_a_phone("Email", action, Some(ActionKind::Read)), "{action}");
        }
        assert!(reads_for_a_phone("notes", "read_notes", Some(ActionKind::Read)));
        assert!(!reads_for_a_phone("notes", "read_notes", None) && !reads_for_a_phone("notes", "read_notes", Some(ActionKind::Change)));
    }

    /// A session rule is the agent's own (#1687): the one Hermes was given for `terminal.run` does not
    /// cover another agent, and nothing covers a caller that runs as no agent but a rule given to none.
    #[test]
    fn a_session_rule_covers_the_agent_it_was_given_to_and_no_other() {
        let run = "Run a command line in its own terminal. What it runs can do anything you can.";
        let rule = |agent: &str| ("terminal".to_string(), "run".to_string(), agent.to_string());
        let as_agent = |agent: &str, rules: Vec<(String, String, String)>| {
            let mut a = at("dangerous", "ask");
            a.mode.session_rules = rules;
            // A desk agent: a token the shell names, with no role and so no reach.
            let held = crate::reach::Held { origin: None, tokened: !agent.is_empty(), agent: (!agent.is_empty()).then(|| agent.to_string()), reach: None };
            a.held_by(&held);
            a
        };
        let given = vec![rule("hermes:main")];
        assert!(decide(&as_agent("hermes:main", given.clone()), "terminal", "run", "sensitive", run).is_ok(), "the agent it was given to");
        assert!(decide(&as_agent("pi:c-1", given.clone()), "terminal", "run", "sensitive", run).is_err(), "another agent asks");
        assert!(decide(&as_agent("", given), "terminal", "run", "sensitive", run).is_err(), "a caller with no agent asks");
        assert!(decide(&as_agent("", vec![rule("")]), "terminal", "run", "sensitive", run).is_ok(), "a rule given to no agent covers none");
        assert!(decide(&as_agent("hermes:main", vec![rule("")]), "terminal", "run", "sensitive", run).is_err());
        let mut unnamed = as_agent("", vec![rule("")]);
        unnamed.held_by(&crate::reach::Held { origin: None, tokened: true, agent: None, reach: None });
        assert!(decide(&unnamed, "terminal", "run", "sensitive", run).is_err(), "a token the shell cannot name is covered by no rule, `\"\"` included");
        let read = mode_from(r#"{"mode":"ask","session_rules":[{"app":"terminal","action":"run","agent":"hermes:main"},{"app":"terminal","action":"run"}]}"#, 0);
        assert_eq!(read.session_rules, vec![rule("hermes:main"), rule("")], "a rule from a shell that named no agent covers no agent");
    }

    /// Whose grant it is. For `shell.send_mail` (strict) a call that names no agent cannot spend an
    /// agent's grant; for any other action (a browser one) it still does, as it always has, until
    /// the shell can tell a surface it launched from anything else (#466, #1640): pinned so nobody
    /// tightens it by accident and stops the Python surfaces.
    #[test]
    fn a_grant_is_spent_only_by_the_agent_it_was_asked_for_for_a_strict_action() {
        let mail = |asked: &str, calling| grant_belongs("a-1", asked, calling, "shell", "send_mail");
        assert!(mail("pi:c-1", Some(Ok("pi:c-1"))).is_ok());
        let other = mail("pi:c-1", Some(Ok("pi:c-2"))).unwrap_err();
        assert!(other.contains("not for the agent making this call") && other.contains("pi:c-1"), "{other}");
        let none = mail("pi:c-1", None).unwrap_err();
        assert!(none.contains("not for the agent making this call") && none.contains("agent `pi:c-1`"), "leaving the token out must not pass as the companion: {none}");
        // A grant asked for no agent: a call naming none spends it; an agent does not.
        assert!(mail("", None).is_ok());
        assert!(mail("", Some(Ok("pi:c-1"))).unwrap_err().contains("by a caller that runs as no agent"));
        // A token that was not believed spends nothing, whoever the grant was for.
        assert!(mail("pi:c-1", Some(Err("no"))).is_err());
        assert!(mail("", Some(Err("no"))).is_err());
    }

    #[test]
    fn a_call_naming_no_agent_still_spends_an_agents_grant_for_any_other_action() {
        for (app, action) in [("browser", "go"), ("browser", "click"), ("blender", "render"), ("notes", "create_note"), ("shell", "agent_run")] {
            let other = |asked: &str, calling| grant_belongs("a-1", asked, calling, app, action);
            assert!(other("pi:c-1", None).is_ok(), "{app}.{action}: a Python surface spends with no token (#466)");
            assert!(other("pi:c-1", Some(Ok("pi:c-1"))).is_ok());
            assert!(other("pi:c-1", Some(Ok("pi:c-2"))).unwrap_err().contains("not for the agent making this call"), "{app}.{action}");
            assert!(other("", None).is_ok());
            assert!(other("", Some(Ok("pi:c-1"))).is_err());
            assert!(other("pi:c-1", Some(Err("no"))).is_err());
        }
    }
}
