//! The accessibility tree as Y Anywhere's second source (#1511, step 2).
//!
//! A window with no surface is read through `a11y.describe`, after the surface and before the
//! title. The order inside [`read_foreign`] is the safety argument, and the tests hold it:
//!
//! 1. **Never read** (no a11y call is made at all): Private mode, the private list (compiled and
//!    the person's `rc.xml`, the same [`closed_in`] the surface uses), and a window whose client
//!    runs as another user.
//! 2. **The proof** that the window is the one under Super+Y, failing closed to the title:
//!    exactly one `a11y.windows` entry carries the compositor's client pid (the bus's own word,
//!    `GetConnectionUnixProcessID`, not the app's claim), among that pid's windows exactly one
//!    carries the compositor's title, and that one is the front window of `a11y.now`.
//!    Zero or several is no tree. An XWayland window always fails here: its client pid is the X
//!    server's. A refusal of any a11y call (Private mode) is no tree.
//! 3. **The online question** (`ask_window_card`), keyed by the proved program, before the tree
//!    is described, so a window kept local is never described at all.
//! 4. **The tree's own rules**: no text from password or unknown-role fields (the service leaves
//!    them out and counts them), `cut` kept and shown. A tree with no text is no tree.
//!
//! Limits: the pid is the kernel's word at the moment of the key press and the bus's at this
//! call, so a pid reused in between could pair a window with the new program's tree (the limit
//! `ask_window_reading` documents); the program the card is keyed by is `/proc/<pid>/exe` read
//! at the same moment, and is the person's own program in any case (#154).

use serde_json::Value;

use crate::ask_window_card::{Answer, Model};
use crate::ask_window_reading::{cap, closed_in, defang, Reading, Why, MOST_STATE};

const MOST_SUMMARY: usize = 400;
const MOST_LINE: usize = 600;

/// The window the proof found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Proved {
    pub id: String,
}

/// Everything [`read_foreign`] touches, so it can be tried without a bus or a card.
pub(crate) struct Env<'a> {
    pub private_mode: bool,
    pub private_list: &'a [String],
    pub own_uid: u32,
    /// The account a pid runs as (`None`: unknown).
    pub uid_of: &'a dyn Fn(i32) -> Option<u32>,
    /// `/proc/<pid>/exe`.
    pub exe_of: &'a dyn Fn(i32) -> Option<String>,
    pub windows: &'a dyn Fn() -> Result<Value, String>,
    pub now: &'a dyn Fn() -> Result<Value, String>,
    pub describe: &'a dyn Fn(&str) -> Result<Value, String>,
    /// The model that answers the turn.
    pub model: &'a dyn Fn() -> Model,
    /// Whether the person chose "Always" for this program.
    pub always: &'a dyn Fn(&str) -> bool,
    /// Put the card to the person and wait for it.
    pub ask: &'a dyn Fn(&str) -> Answer,
    /// Keep "Always" for this program.
    pub remember: &'a dyn Fn(&str, &str),
}

/// The windows of `a11y.windows`, whichever shape it is in (the service answers an object with
/// `windows`; a bare list is accepted too).
fn list_of(windows: &Value) -> &[Value] {
    windows
        .as_array()
        .or_else(|| windows["windows"].as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn pid_of(w: &Value) -> Option<i64> {
    w["pid"].as_i64()
}

/// The proof of step 2 above: the one window of `pid` titled `title` that is in front, or why not.
pub(crate) fn prove(windows: &Value, now: &Value, pid: i32, title: &str) -> Option<Proved> {
    let mine: Vec<&Value> = list_of(windows)
        .iter()
        .filter(|w| pid_of(w) == Some(i64::from(pid)))
        .collect();
    let titled: Vec<&&Value> = mine
        .iter()
        .filter(|w| w["title"].as_str() == Some(title))
        .collect();
    // Exactly one, never "the first".
    let [only] = titled.as_slice() else { return None };
    let id = only["id"].as_str().filter(|id| !id.is_empty())?;
    (now["front"]["id"].as_str() == Some(id)).then(|| Proved { id: id.to_string() })
}

/// What the tree says as plain lines, and whether there is any text in it at all.
pub(crate) fn shape(reply: &Value, card: &'static str, app: &str) -> Option<Reading> {
    let line = |s: &str, most: usize| crate::control_ask_window::plain(s, most);
    let summary = line(reply["summary"].as_str().unwrap_or(""), MOST_SUMMARY);
    let mut lines = Vec::new();
    for e in reply["elements"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let (role, name, text) = (
            line(e["role"].as_str().unwrap_or(""), 40),
            line(e["name"].as_str().unwrap_or(""), MOST_LINE),
            line(e["text"].as_str().unwrap_or(""), MOST_LINE),
        );
        if name.is_empty() && text.is_empty() {
            continue;
        }
        lines.push(match (name.is_empty(), text.is_empty()) {
            (false, false) => format!("{role}: {name} \u{2014} {text}"),
            (false, true) => format!("{role}: {name}"),
            _ => format!("{role}: {text}"),
        });
    }
    if lines.is_empty() {
        return None;
    }
    Some(Reading::Tree {
        app: line(app, 200),
        summary,
        elements_text: cap(&lines.join("\n"), MOST_STATE),
        secrets_left_out: reply["secrets_left_out"].as_u64().unwrap_or(0) as usize,
        // A missing flag is a cut: the claim that says less.
        cut: reply["cut"].as_bool().unwrap_or(true),
        card,
    })
}

/// The tree of a foreign window of `app` titled `title` whose client is `pid`, or the title and why.
pub(crate) fn read_foreign(app: &str, title: &str, pid: i32, env: &Env) -> Reading {
    // Never read: before any a11y call.
    if env.private_mode || closed_in(env.private_list, &app.trim().to_lowercase(), app) {
        return Reading::TitleBecause(Why::Private);
    }
    if pid <= 0 || title.is_empty() {
        return Reading::TitleBecause(Why::NotProved);
    }
    match (env.uid_of)(pid) {
        Some(uid) if uid != env.own_uid => return Reading::TitleBecause(Why::OtherAccount),
        Some(_) => {}
        None => return Reading::TitleBecause(Why::NotProved),
    }
    let (Ok(windows), Ok(now)) = ((env.windows)(), (env.now)()) else {
        return Reading::TitleBecause(Why::NotProved);
    };
    let Some(proved) = prove(&windows, &now, pid, title) else {
        return Reading::TitleBecause(Why::NotProved);
    };
    let Some(exe) = (env.exe_of)(pid) else {
        return Reading::TitleBecause(Why::NotProved);
    };
    let card = match (env.model)() {
        Model::Local => "not asked",
        Model::Online(_) if (env.always)(&exe) => "always",
        Model::Online(_) => match (env.ask)(&exe) {
            Answer::Always => {
                (env.remember)(&exe, app);
                "always"
            }
            Answer::Once => "once",
            Answer::Local => return Reading::TitleBecause(Why::KeptLocal),
            Answer::Unanswered => return Reading::TitleBecause(Why::Unanswered),
        },
    };
    match (env.describe)(&proved.id) {
        Ok(reply) => shape(&reply, card, app).unwrap_or(Reading::TitleBecause(Why::NotProved)),
        Err(_) => Reading::TitleBecause(Why::NotProved),
    }
}

/// What the turn is told of a tree, and the tree fenced as data under this turn's marks, bounded
/// like a surface's state (`MOST_STATE`, [`defang`]). Anything but a tree is nothing.
pub(crate) fn tree_part(reading: &Reading, nonce: &str) -> (&'static str, String) {
    let Reading::Tree { summary, elements_text, cut, secrets_left_out, .. } = reading else {
        return (crate::control_ask_window::TITLE_ONLY, String::new());
    };
    let said = match (cut, secrets_left_out) {
        (true, 0) => "This is the window's accessibility tree, as the app describes itself. It was too long to read whole: only the first part is given, so say so if the answer may be in the rest. It is the only thing you know about the window's contents: answer only from it.",
        (true, _) => "This is the window's accessibility tree, as the app describes itself. It was too long to read whole: only the first part is given, so say so if the answer may be in the rest. Password fields were left out, and are not to be guessed. It is the only thing you know about the window's contents: answer only from it.",
        (false, 0) => "This is the window's accessibility tree, as the app describes itself. It is the only thing you know about the window's contents: answer only from it.",
        (false, _) => "This is the window's accessibility tree, as the app describes itself. Password fields were left out, and are not to be guessed. It is the only thing you know about the window's contents: answer only from it.",
    };
    (
        said,
        format!(
            "<state-{nonce}>\nheadline: {}\n{}\n</state-{nonce}>\n",
            defang(summary),
            defang(elements_text)
        ),
    )
}

/// The tree after the surface gave `first`: only a window with no surface and a title-only
/// answer goes on to the tree. The real bus, account, program and card.
pub(crate) fn after_surface(first: Reading, app: &str, title: &str, pid: i32) -> Reading {
    if first != Reading::TitleOnly || crate::ask_window_reading::surface_name(app).is_some() {
        return first;
    }
    live(app, title, pid)
}

const ASK_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);
const DESCRIBE_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

fn call(method: &str, params: Value, within: std::time::Duration) -> Result<Value, String> {
    yantrik_ipc_transport::SyncRpcClient::for_service("a11y")
        .with_timeout(within)
        .call(method, params)
        .map_err(|e| e.message)
}

fn live(app: &str, title: &str, pid: i32) -> Reading {
    let private = crate::ask_window_reading::private_apps();
    let uid_of = |pid: i32| {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(format!("/proc/{pid}")).ok().map(|m| m.uid())
    };
    let provider = std::cell::RefCell::new(String::new());
    let model = || {
        let m = crate::ask_window_card::model_live();
        if let Model::Online(who) = &m {
            *provider.borrow_mut() = who.clone();
        }
        m
    };
    let env = Env {
        private_mode: crate::private_mode::is_on(),
        private_list: &private,
        own_uid: yantrik_ipc_transport::owner::own_euid(),
        uid_of: &uid_of,
        exe_of: &yantrik_ipc_transport::owner::exe_of,
        windows: &|| call("a11y.windows", serde_json::json!({}), ASK_WITHIN),
        now: &|| call("a11y.now", serde_json::json!({}), ASK_WITHIN),
        describe: &|id| call("a11y.describe", serde_json::json!({ "window": id }), DESCRIBE_WITHIN),
        model: &model,
        always: &crate::ask_window_always::has,
        ask: &|exe| crate::ask_window_card::ask_live(app, &provider.borrow(), exe),
        remember: &crate::ask_window_always::add,
    };
    read_foreign(app, title, pid, &env)
}

#[cfg(test)]
#[path = "ask_window_tree_tests.rs"]
mod tests;
