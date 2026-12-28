//! The online question (#1511, step 2): "Send what I read in {App} to {Provider}?"
//!
//! Super+Y is consent to look, not to send. When the model that answers is online and the window is
//! not a Yantrik surface, the person is asked before the tree enters the turn. It is the shell's own
//! approval card (`approvals::request_worded`), pressed by the person, so a Mind can never answer it.
//!
//! Whether the model is online is not guessed here: it is the answering row of `runs_on` and its
//! `destination()`, put in words by `assistant_words::destination_line`, the same line the composer
//! shows. Only a line that says the model runs on this computer is local; a line this cannot
//! read is treated as online (the question is asked).

use std::time::{Duration, Instant};

use crate::approvals::{self, Asked, Outcome, Verified, Wording};

/// The longest the card is waited for. Past it the answer is from the title, and says so.
pub(crate) const CARD_WITHIN: Duration = Duration::from_secs(45);

/// Who answers the turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Model {
    Local,
    /// Online, by `provider` ("Groq").
    Online(String),
}

/// How the person answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// "Always for {App}": kept for the program. The shell's card has no third button to press
    /// it yet, so only tests make it.
    #[cfg_attr(not(test), allow(dead_code))]
    Always,
    /// "Just this once": nothing is kept.
    Once,
    /// "Keep it here".
    Local,
    /// Not answered in time, or withdrawn.
    Unanswered,
}

/// The model as `RunsOn::destination()` says it. Local means "Stays on this machine" and nothing
/// else: "Runs in this process" is said when a fallback could take the words elsewhere, and the
/// composer's display summary ("Answered on this computer") is never the test (review of #1513, H1).
pub(crate) fn classify(destination: &str) -> Model {
    if destination.trim().starts_with(crate::runs_on::STAYS_HERE) {
        return Model::Local;
    }
    let said = crate::assistant_words::destination_line(destination);
    match said.strip_prefix("Answered online by ") {
        Some(who) if !who.trim().is_empty() => Model::Online(who.trim().to_string()),
        _ => Model::Online("your model".into()),
    }
}

/// The model answering the person's turns now.
pub(crate) fn model_live() -> Model {
    // A decision (does the window's text go online without asking?): every file read now.
    let rows = crate::wire::runs_on_card::current_fresh();
    match rows.iter().find(|r| r.answering) {
        Some(row) if row.stays_here() => Model::Local,
        Some(row) => classify(&row.destination()),
        None => Model::Online("your model".into()),
    }
}

/// Programs that can show passwords and keys on their own screen. `app` is an exe basename, an app
/// id or a name: its last dot segment is matched, whole or as `{terminal}-…` (`wezterm-gui`,
/// `st-256color`, `gnome-terminal-server`). Being broad only takes "Always" away (review S1).
pub(crate) fn is_terminal(app: &str) -> bool {
    const TERMINALS: &[&str] = &[
        "foot", "footclient", "alacritty", "kitty", "xterm", "urxvt", "urxvtd", "wezterm",
        "konsole", "gnome-terminal", "terminal", "xfce4-terminal", "terminator", "tilix", "st",
        "yantrik-terminal", "ptyxis", "ptyxis-agent", "kgx", "console", "ghostty", "blackbox",
        "mate-terminal", "lxterminal", "qterminal", "sakura", "terminology", "guake", "tilda",
        "yakuake", "cool-retro-term", "contour", "rio", "deepin-terminal",
    ];
    let app = yantrik_ipc_contracts::framework_apps::without_instance(app.trim()).to_lowercase();
    let last = app.rsplit('.').next().unwrap_or(&app);
    TERMINALS.iter().any(|t| last == *t || last.strip_prefix(t).is_some_and(|rest| rest.starts_with('-')))
}

/// The card's title and the sentence under it, as the issue words them.
pub(crate) fn words(app: &str, provider: &str) -> (String, String) {
    let app = crate::control_ask_window::plain(app, 60);
    let provider = crate::control_ask_window::plain(provider, 60);
    let mut body = format!(
        "{app} isn't a Yantrik app, so I'd read its window myself. Your model is online: the words in this window would leave this computer."
    );
    if is_terminal(&app) {
        body.push_str(" A terminal can show passwords and keys.");
    }
    (format!("Send what I read in {app} to {provider}?"), body)
}

/// How a finished card was answered.
pub(crate) fn answer_of(outcome: Option<(Outcome, String)>) -> Option<Answer> {
    outcome.map(|(o, _)| match o {
        Outcome::Allowed => Answer::Once,
        Outcome::Denied => Answer::Local,
        Outcome::Unanswered | Outcome::Withdrawn => Answer::Unanswered,
    })
}

/// Put the card to the person and wait for the press, at most [`CARD_WITHIN`].
///
/// The buttons are the shell's two: "Just this once" and "Keep it here". The card's third
/// choice, "Always for {App}", needs a button the shell's card does not have yet; the program is
/// kept (`ask_window_always`) when an answer says [`Answer::Always`].
///
/// `card_up` is told the card's id once it is up, and answers whether the turn is still wanted
/// (`control_ask_window::card_up`): a turn cancelled before its card was raised gets the card
/// withdrawn at once, and a turn cancelled later has it withdrawn by the cancel (N1).
pub(crate) fn ask_live(app: &str, provider: &str, exe: &str, standing: bool, card_up: &dyn Fn(&str) -> bool) -> Answer {
    // The third button, "Always for {App}", is the next change: it is offered only when `standing`.
    let _ = standing;
    let (title, body) = words(app, provider);
    let verified = Verified {
        line: "Y Anywhere, asking before it sends a window's words".into(),
        exe: String::new(),
        ..Default::default()
    };
    let asked = Asked {
        app: "shell",
        action: "ask_about_window",
        grade: "sensitive",
        purpose: &title,
        published: &title,
        target: exe,
        explained: &body,
    };
    let wording = Wording {
        confirm: "Just this once".into(),
        decline: "Keep it here".into(),
        asker: "Asked by Y Anywhere \u{b7} only you can answer it".into(),
        once_only: true,
    };
    let Ok(card) = approvals::request_worded(
        "Y Anywhere",
        verified,
        asked,
        serde_json::json!({ "app": app, "program": exe }),
        wording,
    ) else {
        return Answer::Unanswered;
    };
    if !card_up(&card.id) {
        approvals::stored::withdraw(&card.id);
        return Answer::Unanswered;
    }
    wait_for(&card.id, CARD_WITHIN, &|| card_up(""))
}

/// Wait up to `within` for the card `id` to be answered. At the time-out, or once `wanted` says the
/// turn has lost its reader (R1), the card is taken back, so it cannot be pressed after the question
/// has gone: until it expired on its own (two minutes) "Just this once" would do nothing, and the
/// card would say it did (review of #1513, N6). A press that lands as the card is taken back at the
/// time-out is the person's answer, and is honoured (R7); a press for a turn that has lost its
/// reader is not, since nobody would read the answer (S2).
pub(crate) fn wait_for(id: &str, within: Duration, wanted: &dyn Fn() -> bool) -> Answer {
    let started = Instant::now();
    loop {
        if let Some(answer) = answer_of(approvals::outcome(id)) {
            return answer;
        }
        let still_wanted = wanted();
        let timed_out = started.elapsed() >= within;
        if timed_out || !still_wanted {
            if !approvals::stored::withdraw(id) && still_wanted {
                return answer_of(approvals::outcome(id)).unwrap_or(Answer::Unanswered);
            }
            return Answer::Unanswered;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
