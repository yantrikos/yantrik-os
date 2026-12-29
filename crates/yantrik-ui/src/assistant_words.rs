//! What the assistant's panel says when something was refused, unanswered or sent somewhere.
//!
//! The first-minute audit (#1504) found the panel saying "Couldn't use web go — REFUSED — nothing
//! was run", "Not answered: browser.go — asked 07:23" and a raw model id. Each was true and none
//! was plain. This is the one table that turns a refusal reason and an action id into a
//! sentence, so the timeline, the approval record and the composer's line never disagree.
//!
//! Only what a person reads changes. Action ids, refusal codes and config keys are untouched:
//! other programs depend on them.

/// What the assistant is called when the person has not named it.
pub const DEFAULT_NAME: &str = "Yantrik";

/// Only the person's setting names the assistant. The attached provider has a
/// separate identity. Treat the old Pi placeholder like an unset name.
pub fn assistant_name(setting: &str) -> String {
    match setting.trim() {
        "" => DEFAULT_NAME,
        name if name.eq_ignore_ascii_case("pi") => DEFAULT_NAME,
        name => name,
    }
    .to_string()
}

/// What an action is, as a verb phrase after "didn't": `browser.go` → "open a web page".
///
/// One table of the actions that most often reach a card. An id that is not in it is said in its
/// own words, never hidden: `notes.delete_note` → "Notes: delete note". The approval record is
/// the trail of what a person allowed, so it must still say what they said yes to.
/// [`FALLBACK_ACTION`] is only for an id that is empty or cannot be parsed.
pub fn action_phrase(id: &str) -> String {
    const TABLE: &[(&str, &str)] = &[
        ("browser.go", "open a web page"),
        ("browser.open", "open a web page"),
        ("browser.type", "type into a web page"),
        ("browser.click", "click on a web page"),
        ("shell.agent_run", "start a helper"),
        ("shell.request_approval", "ask you first"),
        ("terminal.run", "run a command"),
        ("files.delete", "delete a file"),
        ("files.move", "move a file"),
        ("files.write", "change a file"),
        (
            "calendar.delete_event",
            "delete an event from your calendar",
        ),
        ("calendar.add_event", "add an event to your calendar"),
        ("email.send", "send an email"),
        ("mail.send", "send an email"),
        ("shell.screenshot_screen", "take a picture of your screen"),
        ("shell.read_screen", "read your screen"),
        ("shell.record_start", "start recording your screen"),
        ("shell.record_stop", "stop recording your screen"),
        ("shell.open_capture", "open a saved capture"),
        ("shell.set_mic_mute", "mute or unmute your microphone"),
        ("shell.set_do_not_disturb", "change Do Not Disturb"),
        ("shell.set_auto_lock", "change when the screen locks"),
        ("shell.pin_app", "pin an app to the dock"),
        ("shell.run_recipe", "start a recipe"),
        ("shell.pause_recipe", "pause a recipe"),
        ("shell.cancel_recipe", "stop a recipe"),
        ("shell.web_search", "use web search"),
        ("shell.web_fetch", "read a web page"),
    ];
    let id = id.trim().to_ascii_lowercase();
    if let Some((_, said)) = TABLE.iter().find(|(known, _)| *known == id) {
        return (*said).to_string();
    }
    in_its_own_words(&id).unwrap_or_else(|| FALLBACK_ACTION.to_string())
}

/// `notes.delete_note` → "Notes: delete note". `None` when the id is not `app.action` made of
/// words.
fn in_its_own_words(id: &str) -> Option<String> {
    let (app, action) = id.split_once('.')?;
    if app.contains(char::is_whitespace) {
        return None;
    }
    let words = |s: &str| -> Option<String> {
        let w = s.replace(['_', '-', '.'], " ");
        let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
        (!w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || c == ' ')).then_some(w)
    };
    let action = words(action)?;
    let app = match yantrik_ui_kit::app_names::APP_NAMES
        .iter()
        .find(|(k, _)| *k == app)
    {
        Some((_, name)) => (*name).to_string(),
        None => {
            let w = words(app)?;
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect())?
        }
    };
    Some(format!("{app}: {action}"))
}

/// What an action that is empty or cannot be parsed is called.
pub const FALLBACK_ACTION: &str = "do something on this computer";

/// One sentence for why a step was refused, whatever words the refusal arrived in. `reason` is the
/// raw text; `doing` is the action's phrase ("open a web page"), or "" when it is not known.
pub fn refusal_sentence(reason: &str, doing: &str) -> String {
    // An act that was allowed and then failed (`yos-mcp` `app_said_no`: "the app answered with an error"): the app's own
    // sentence, before any word in it that means something else here. "It wasn't allowed" stays for a ceiling, a rule, Plan mode.
    app_error(reason).or_else(|| bridge_sentence(reason, doing)).unwrap_or_else(|| not_allowed(doing))
}

/// "It wasn't allowed, so it didn't …": a refusal that none of the bridge's sentences names.
fn not_allowed(doing: &str) -> String {
    format!("It wasn\u{2019}t allowed, so it didn\u{2019}t {}.", doing_of(doing))
}

fn doing_of(doing: &str) -> String {
    let doing = if doing.trim().is_empty() { FALLBACK_ACTION } else { doing.trim() };
    if doing.contains(": ") { format!("do \u{201c}{doing}\u{201d}") } else { doing.to_string() }
}

/// What the bridge's own words (`yos-mcp`) and the shell's fixed sentences say happened, by what happened, before any word in them
/// that means something else: a card that was never shown is not a no, and "private state" in a refusal is a conversation that read
/// some, not Private mode. `None` when they say nothing of the kind.
fn bridge_sentence(reason: &str, doing: &str) -> Option<String> {
    let r = reason.to_ascii_lowercase();
    let doing = &doing_of(doing);
    Some(if r.contains("grant could not be spent") {
        format!("Your yes could not be used, so it didn\u{2019}t {doing}.")
    } else if r.contains("could not be asked") || r.contains("no card could be raised") || r.contains("no approval") {
        format!("Couldn\u{2019}t ask you, so it didn\u{2019}t {doing}.")
    } else if r.contains("did not say which request") {
        format!("The desktop didn\u{2019}t confirm the question, so it didn\u{2019}t {doing}.")
    } else if r.contains("the desktop stopped answering") {
        format!("The desktop stopped answering, so it didn\u{2019}t {doing}.")
    } else if r.contains("is in plan mode") {
        format!("Plan mode is on, so it didn\u{2019}t {doing}.")
    } else if r.contains("said no to a") && r.contains("a moment ago") && r.contains("more seconds") {
        // Held back with no card (`agent_asks::quiet_sentence`): the no was an earlier one, not an answer to a card of this turn.
        "Not asked again: you said no a moment ago.".to_string()
    } else if r.contains("the screen is locked") {
        format!("The screen is locked, so it didn\u{2019}t {doing}.")
    } else if r.contains("the turn was stopped") {
        format!("The turn was stopped, so it didn\u{2019}t {doing}.")
    } else if r.contains("denied") || r.contains("declined") || r.contains("said no") || r.contains("not allowed") {
        format!("You said no, so it didn\u{2019}t {doing}.")
    } else if r.contains("expired")
        || r.contains("nobody answered")
        || r.contains("timed out")
        || r.contains("not answered")
        || r.contains("did not answer")
    {
        format!("Nobody answered in time, so it didn\u{2019}t {doing}.")
    } else if r.contains("private") {
        format!("Private mode is on, so it didn\u{2019}t {doing}.")
    } else if (r.contains("grant") || r.contains("the allow for this")) && r.contains("spent") {
        format!("The permission had already been used, so it didn\u{2019}t {doing}.")
    } else {
        return None;
    })
}

/// The longest an app's words are said, in characters.
const MOST: usize = 240;

/// An app's text made safe to show as words: control, hidden and direction signs dropped (`invisible::is_invisible`, as
/// `status_for_describe` does), quote signs turned into plain ones so that it cannot close a quotation, on one line, bounded.
fn plain_words(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .filter(|c| !yantrik_invisible::is_invisible(*c))
        .map(|c| if matches!(c, '"' | '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' | '\u{ab}' | '\u{bb}' | '\u{2033}' | '\u{3003}' | '\u{ff02}') { '\'' } else { c })
        .collect();
    let said = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if said.chars().count() > MOST {
        said.chars().take(MOST - 1).collect::<String>().trim_end().to_string() + "\u{2026}"
    } else {
        said
    }
}

/// What the app said when it was allowed and failed: what follows "refused:" in the bridge's "the app answered with an error"
/// line, as [`plain_words`]. `None` for any other refusal or an empty reason.
fn app_said(reason: &str) -> Option<String> {
    if !reason.to_ascii_lowercase().contains("the app answered with an error") {
        return None;
    }
    let (_, why) = reason.split_once("refused:")?;
    let why = plain_words(why);
    let why = why.strip_prefix("Error:").unwrap_or(&why).trim();
    (!why.is_empty()).then(|| why.to_string())
}

/// The app's own sentence of an act that ran and failed, standing alone, with its capital and full stop.
fn app_error(reason: &str) -> Option<String> {
    let said = app_said(reason)?;
    let mut chars = said.chars();
    let first: String = chars.next().into_iter().flat_map(char::to_uppercase).collect();
    let mut said = first + chars.as_str();
    if !said.ends_with(['.', '!', '?', '\u{2026}']) {
        said.push('.');
    }
    Some(said)
}

/// The desktop speaks first, naming who failed, and what the app said stands in quotation marks that it cannot close.
fn speaks_first(who: &str, said: &str) -> String {
    format!("{who} did not work. It said: \u{201c}{}\u{201d}", plain_words(said))
}

/// The text after "refused:", or all of it.
fn after_refused(reason: &str) -> &str {
    reason.split_once("refused:").map_or(reason, |(_, why)| why).trim()
}

/// Whether the bridge turned a call away unread because the mind wrote it wrong (`yos-mcp` `_NEVER_BEGAN`): an argument that is
/// missing, unknown or of the wrong kind, or an action the app does not have.
fn asked_wrong(reason: &str) -> bool {
    let r = reason.to_ascii_lowercase();
    r.contains("not done") && {
        let why = after_refused(&r);
        why.contains("needs argument ") || why.contains("has no argument ") || (why.contains("argument `") && why.contains("` must be ")) || why.contains("has no action ")
    }
}

/// The shell's own sentences for a search or a page read that was not made (`control_web.rs`): the person's answer, and what
/// stood in its way. Anything else the shell says of its web actions is an error and is said as one.
fn web_sentence(why: &str) -> bool {
    let w = why.to_ascii_lowercase();
    [
        "the person said no",
        "the last card for a",
        "nobody answered the card",
        "the allow for this had already been spent",
        "private mode is on",
        "this desktop is in plan mode",
        "the screen is locked",
        "the turn was stopped",
    ]
    .iter()
    .any(|start| w.trim_start_matches("error:").trim_start().starts_with(start))
}

/// A refused step as one sentence, from the action it carried: `target` is the step's tool or
/// act id (`browser.go`), the same one the old "Couldn't use web go" was made from. `ended` is whether the step was the last
/// thing the mind did in its turn.
pub fn refused_step(reason: &str, name: &str, target: &str, ended: bool) -> String {
    let (target, name) = (target.trim(), name.trim());
    let act = if target.contains('.') {
        target
    } else if name.contains('.') {
        name
    } else {
        ""
    };
    let doing = if !act.is_empty() {
        action_phrase(act)
    } else {
        // A tool with no app in its id, said in its own words: "use image resize".
        let words: Vec<&str> = name
            .split(['_', '-', ':'])
            .filter(|w| !w.is_empty())
            .collect();
        let plain = words.iter().all(|w| w.chars().all(char::is_alphanumeric));
        if words.is_empty() || !plain {
            String::new()
        } else {
            format!("use {}", words.join(" ").to_lowercase())
        }
    };
    let act = act.to_ascii_lowercase();
    let why = after_refused(reason);
    // The shell raises the card of its web actions itself: the person's answer comes back as an action error with the bridge's
    // line in front. Only for these two, and only its fixed sentences: a note app that says "denied" is not "You said no".
    if matches!(act.as_str(), "shell.web_search" | "shell.web_fetch") && web_sentence(why) {
        return bridge_sentence(why, &doing).unwrap_or_else(|| not_allowed(&doing));
    }
    if asked_wrong(reason) {
        let end = if ended { "did not do it" } else { "tries again" };
        return format!("It asked in a way the app does not take, and {end}.");
    }
    if let Some(said) = app_said(reason) {
        // Every app but the shell: the desktop says which app and which action, and the app's words stand in quotation marks.
        return if act.starts_with("shell.") {
            app_error(reason).unwrap_or(said)
        } else {
            let who = in_its_own_words(&act).unwrap_or_else(|| "It".to_string());
            speaks_first(&who, &said)
        };
    }
    let known = bridge_sentence(why, &doing);
    // A page's own no (`PAGE:` in the app, a covered button) reaches the panel as the words after "refused:": none of the
    // bridge's sentences, not the machine's ceiling, and not an act turned away unread.
    let ceiling = why.contains(" is graded ") || why.contains("Refusing") || why.contains("was NOT asked");
    if act.starts_with("browser.") && known.is_none() && !ceiling && !why.is_empty() && !reason.contains("not done") {
        let action = in_its_own_words(&act).and_then(|w| w.split_once(": ").map(|(_, a)| a.to_string())).unwrap_or_default();
        return speaks_first(&format!("Web page: {action}"), why);
    }
    // A refusal's words alone can be the app's, the bridge's or the shell's: the old chain, from the whole reason.
    refusal_sentence(reason, &doing)
}

/// Whether a step's result is a refusal in the mind's capital-letter words.
pub fn is_refusal(text: &str) -> bool {
    text.contains("REFUSED")
}

/// Whether a step's result is the bridge's note to the mind on a correction of its own that needed nobody (`yos-mcp`, "it corrects
/// something you made"): the step's words and the receipt with Take back say it to the person. Only that one: that something ran
/// unasked in Auto or Bypass is said to them as before.
pub fn is_unasked_note(text: &str) -> bool {
    text.trim_start().strip_prefix("Nobody was asked about ").is_some_and(|rest| rest.split_once(": ").is_some_and(|(_, why)| why.starts_with("it corrects something you made")))
}

/// "You didn't answer: open a web page (7:23)": an approval nobody answered, as it stays in the
/// conversation. `asked_at` is the clock text the record kept ("07:23").
pub fn unanswered_line(app: &str, action: &str, asked_at: &str) -> String {
    let doing = action_phrase(&format!("{}.{}", app.trim(), action.trim()));
    let at = asked_at.trim().trim_start_matches('0');
    if at.is_empty() {
        format!("You didn\u{2019}t answer: {doing}")
    } else {
        format!("You didn\u{2019}t answer: {doing} ({at})")
    }
}

/// The composer's line: "Answered online by Groq", or "Answered on this computer" when the model
/// runs here. `line` is `RunsOn::destination()`; the model id and fallbacks it carries are not
/// said here (they are in the panel's Details).
pub fn destination_line(line: &str) -> String {
    let line = line.trim();
    if line.is_empty() {
        return String::new();
    }
    if let Some(rest) = line.strip_prefix("Sends your message and conversation context to: ") {
        let whom = rest.split(" \u{b7} ").next().unwrap_or(rest).trim();
        return format!("Answered online by {whom}");
    }
    if line.starts_with("Stays on this machine") || line.starts_with("Runs in this process") {
        return "Answered on this computer".to_string();
    }
    // Nothing is sent, or a state the line explains itself: already plain.
    line.to_string()
}

/// The words of the permission menu: the label and the one line under it, by mode id (#1712).
/// One vocabulary: Plan, Ask, Auto, Bypass. The legacy `bypass` parses as Auto, as in
/// `Mode::parse`; an unrecognised id reads as the strictest-sounding fallback, Ask.
pub fn mode_words(mode: &str) -> (&'static str, &'static str) {
    use crate::mind_mode::Mode;
    match Mode::parse(mode).unwrap_or(Mode::Ask) {
        Mode::Plan => ("Plan", "Can read. Cannot make changes."),
        Mode::Ask => ("Ask", yantrik_ipc_contracts::action_kind::ask_line()),
        Mode::Auto => (
            "Auto",
            "Routine actions can run. Dangerous actions and actions that cannot be undone still ask.",
        ),
        Mode::Bypass => (
            "Bypass",
            "Nothing will ask. This includes sending mail and deleting things for good.",
        ),
    }
}

/// The status chip: the mode's own word, the same as the menu's. The assistant's name no longer
/// appears on it; `name` is kept so callers need not change.
pub fn chip_words(_name: &str, mode: &str) -> String {
    mode_words(mode).0.to_string()
}

/// "What Robin is doing", the quick-settings tile that was "Mind View".
pub fn doing_tile(name: &str) -> String {
    format!("What {} is doing", assistant_name(name))
}

#[cfg(test)]
#[path = "assistant_words_apps_tests.rs"]
mod apps_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const REASONS: &[&str] = &[
        "refused: no card could be raised.",
        "denied by the person",
        "expired: nobody answered",
        "private mode is on",
        "the grant had already been spent",
        "REFUSED \u{2014} the app answered with an error. It may have begun: read its state before you repeat it. refused: Error: the page asked for a bot check",
        "something nobody planned for",
        "",
    ];
    const ACTIONS: &[&str] = &[
        "browser.go",
        "shell.agent_run",
        "terminal.run",
        "calendar.delete_event",
        "email.send",
        "arcade.x_y_z_w",
        "weird",
        "",
    ];

    fn plain(s: &str) -> bool {
        // No dotted id, no capitals-only word, no model id.
        !s.split_whitespace().any(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '/');
            (w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase()))
                || (w.contains('.') && w.chars().any(|c| c.is_alphabetic()) && !w.ends_with('.'))
                || w.contains('/')
                || w.contains("gpt-")
        })
    }

    #[test]
    fn every_refusal_reason_and_action_has_a_plain_sentence() {
        for reason in REASONS {
            for action in ACTIONS {
                let said = refusal_sentence(reason, &action_phrase(action));
                assert!(plain(&said), "{reason:?} / {action:?}: {said}");
                assert!(said.ends_with('.'), "{said}");
            }
        }
        assert_eq!(
            refusal_sentence(
                "refused: no card could be raised.",
                &action_phrase("browser.go")
            ),
            "Couldn\u{2019}t ask you, so it didn\u{2019}t open a web page."
        );
    }

    /// A call held back for a no without a card says so; only a card declined in this turn is "You said no".
    #[test]
    fn a_call_held_back_for_an_earlier_no_is_not_called_a_no_to_a_card() {
        let held = "the person said no to a search from you a moment ago, so no search from you is put in front of them for 250 more seconds, \
                    whatever it says. Do not ask again unless they bring it up. Nothing was sent.";
        assert_eq!(refusal_sentence(held, "use web search"), "Not asked again: you said no a moment ago.");
        let asked = "the person said no to this search. Nothing was sent. That is an answer, not an error: do not ask again unless they bring it up.";
        assert_eq!(refusal_sentence(asked, "use web search"), "You said no, so it didn\u{2019}t use web search.");
    }

    /// An act that was allowed and then failed is not one that was not allowed: the app's own sentence is said (for every app).
    #[test]
    fn an_allowed_act_that_failed_says_what_the_app_said_and_not_that_it_was_not_allowed() {
        let lead = "REFUSED \u{2014} the app answered with an error. It may have begun: read its state before you repeat it. refused: ";
        let bot = format!("{lead}Error: The search could not run: DuckDuckGo asked for a bot check, and Google asked for a bot check.");
        let said = refused_step(&bot, "act", "shell.web_search", false);
        assert_eq!(said, "The search could not run: DuckDuckGo asked for a bot check, and Google asked for a bot check.");
        assert!(!said.contains("allowed"), "{said}");
        // Any app, and a word in its error that means something else in a refusal ("denied", "private") stays its own.
        let notes = refused_step(&format!("{lead}the note is private and its folder was denied by the disk"), "act", "notes.new_note", false);
        assert_eq!(notes, "Notes: new note did not work. It said: \u{201c}the note is private and its folder was denied by the disk\u{201d}");
        // A line of the app's, bounded and on one line.
        let long = refused_step(&format!("{lead}{}", "x ".repeat(400)), "act", "notes.new_note", false);
        assert!(long.chars().count() <= 300 && !long.contains('\n'), "{long}");
        // Nothing said after "refused:": the old sentence. A ceiling, a rule, Plan mode keep their own words.
        assert_eq!(refused_step(&format!("{lead}"), "act", "browser.go", false), "It wasn\u{2019}t allowed, so it didn\u{2019}t open a web page.");
        assert_eq!(refused_step("REFUSED: denied", "act", "browser.go", false), "You said no, so it didn\u{2019}t open a web page.");
    }

    #[test]
    fn a_refused_step_keeps_its_action() {
        assert_eq!(
            refused_step("REFUSED: no card could be raised.", "act", "browser.go", false),
            "Couldn\u{2019}t ask you, so it didn\u{2019}t open a web page."
        );
        assert_eq!(
            refused_step("REFUSED: denied", "browser.go", "", false),
            "You said no, so it didn\u{2019}t open a web page."
        );
        assert_eq!(
            refused_step("REFUSED: denied", "image_resize", "", false),
            "You said no, so it didn\u{2019}t use image resize."
        );
        assert!(refused_step("REFUSED: denied", "", "", false).contains(FALLBACK_ACTION));
        let own = refused_step("REFUSED: denied", "act", "notes.delete_note", false);
        assert!(own.contains("Notes: delete note"), "{own}");
        assert!(!own.contains(FALLBACK_ACTION), "{own}");
    }

    /// The bridge's own words (`yos-mcp`, `ask_the_person`), which name private state after the answer.
    #[test]
    fn the_persons_answer_is_said_and_not_the_reason_for_the_card() {
        let private = " This conversation has already read private state (notes).";
        let no = format!("REFUSED — nothing was run. refused: the person at the machine was asked to allow browser.go and said no.{private}");
        assert_eq!(refused_step(&no, "act", "browser.go", false), "You said no, so it didn\u{2019}t open a web page.");
        let silent = format!("REFUSED — nothing was run. refused: the person at the machine was asked to allow browser.go and did not answer within 120s.{private}");
        assert_eq!(refused_step(&silent, "act", "browser.go", false), "Nobody answered in time, so it didn\u{2019}t open a web page.");
    }

    /// Every sentence the bridge (`deploy/yantrik-os/yos-mcp`: `ask_the_person`, `decide`, and `run_tool` for a grant that
    /// could not be spent) can answer an act with, for `browser.go`, and the line the person reads for it. A refusal is
    /// never said as something it was not: the person did not say no to a card that was never shown, and Private mode is
    /// not on because a conversation read private state.
    #[test]
    fn each_sentence_the_bridge_can_answer_with_is_the_line_it_should_be() {
        const DOING: &str = "open a web page";
        let line = |what: &str| format!("{what}, so it didn\u{2019}t {DOING}.");
        let asked_no = "the person at the machine was asked to allow browser.go and said no. Nothing was run and nothing was changed. This is an answer, not an error: do not ask again and do not look for another route to the same effect. Say what you were going to do and leave it with them.";
        let not_asked = |why: &str| format!("the person could not be asked about browser.go, and from a conversation that has read private state it is never run unasked, so nothing was run: {why}. Do not look for another route to the same effect: tell them what you wanted to do and let them decide.");
        let cases: Vec<(&str, String, String)> = vec![
            ("said no", asked_no.into(), line("You said no")),
            ("said no, after a private read", format!("{asked_no} This conversation has already read private state (notes)."), line("You said no")),
            ("did not answer", "the person at the machine was asked to allow browser.go and did not answer within 120s, so nothing was run. They were probably away from the keyboard. Tell them what you were trying to do; they can ask you to try it again.".into(), line("Nobody answered in time")),
            ("grant already spent", "the grant for browser.go had already been spent, so nothing was run. A grant covers one action once; ask again if it still needs doing.".into(), line("The permission had already been used")),
            ("grant could not be spent", "the person allowed browser.go, but the grant could not be spent: the arguments differ from what they were shown. Nothing was run. Tell them it did not go through.".into(), line("Your yes could not be used")),
            ("the desktop stopped answering", "the person was shown a card asking them to allow browser.go, and then the desktop stopped answering: it stopped answering. It was asked again every 2s for 120s and never replied. Nothing was run here. They may have allowed it; this bridge cannot tell, and it will not run it on a guess.".into(), line("The desktop stopped answering")),
            ("no request id", "the desktop was asked to put an approval card up for browser.go and did not say which request it was, so there is nothing to wait on. Nothing was run.".into(), line("The desktop didn\u{2019}t confirm the question")),
            ("address could not be shown", "the person could not be asked about opening this address, so nothing was opened: the address is too long for a card. Tell them what you wanted to open and let them decide; a shorter address may be one a card can show.".into(), line("Couldn\u{2019}t ask you")),
            ("could not be asked, from a private read", not_asked("approvals are off"), line("Couldn\u{2019}t ask you")),
            ("could not be asked, a card was refused", not_asked("the desktop denied the card"), line("Couldn\u{2019}t ask you")),
            ("no card raised in a private conversation", "the desktop (mode auto) raised no card, so the person could not be asked about browser.go \u{2014} and from a conversation that has read private state it is never run unasked. Nothing was run. Its shell predates the rule that asks in every mode; it needs an update.".into(), line("Couldn\u{2019}t ask you")),
            ("above the session's ceiling, and no card", "browser.go is graded sensitive, above this session's standard ceiling, so it needs the person at the machine to allow it \u{2014} and they could not be asked: no screen. Nothing was run and nothing was changed. Tell them what you were trying to do and let them decide.".into(), line("Couldn\u{2019}t ask you")),
            ("the machine's ceiling", "browser.go is graded dangerous, and this machine does not allow callers like this past standard (`tool_permission`, on the AI page in Settings). The person was NOT asked, because nothing they could answer would let it run.".into(), line("It wasn\u{2019}t allowed")),
            ("plan mode", "the desktop is in plan mode, so browser.go was NOT run and nothing on this machine was changed. This is a setting, not a failure. They switch the mode from the chip in the status bar.".into(), line("Plan mode is on")),
            ("a grade this OS does not define", "browser.go is graded None, which is not a level this OS defines. Refusing.".into(), line("It wasn\u{2019}t allowed")),
        ];
        for (what, said, shown) in cases {
            for wrapped in [said.clone(), format!("REFUSED \u{2014} nothing was run. refused: {said}")] {
                assert_eq!(refusal_sentence(&wrapped, DOING), shown, "{what}: {wrapped}");
            }
        }
    }

    #[test]
    fn an_empty_or_unparseable_action_is_the_fallback() {
        assert_eq!(action_phrase("browser.go"), "open a web page");
        assert_eq!(action_phrase(""), FALLBACK_ACTION);
        assert_eq!(action_phrase("weird"), FALLBACK_ACTION);
        assert_eq!(action_phrase("a b.c"), FALLBACK_ACTION);
        for id in ACTIONS {
            assert!(plain(&action_phrase(id)), "{id}");
        }
    }

    #[test]
    fn an_unknown_action_is_said_in_its_own_words_in_the_record() {
        assert_eq!(action_phrase("notes.delete_note"), "Notes: delete note");
        assert_eq!(
            action_phrase("sysmonitor.kill_process"),
            "System Monitor: kill process"
        );
        assert_eq!(action_phrase("zzz.qqq"), "Zzz: qqq");
        for id in [
            "notes.delete_note",
            "sysmonitor.kill_process",
            "arcade.x_y_z_w",
        ] {
            let said = action_phrase(id);
            assert!(!said.contains('.') && !said.contains('_'), "{said}");
            assert_ne!(said, FALLBACK_ACTION);
        }
        let line = unanswered_line("notes", "delete_note", "12:04");
        assert_eq!(line, "You didn\u{2019}t answer: Notes: delete note (12:04)");
        let refused = refusal_sentence("denied", &action_phrase("notes.delete_note"));
        assert_eq!(
            refused,
            "You said no, so it didn\u{2019}t do \u{201c}Notes: delete note\u{201d}."
        );
    }

    #[test]
    fn an_unanswered_approval_reads_as_a_sentence() {
        assert_eq!(
            unanswered_line("browser", "go", "07:23"),
            "You didn\u{2019}t answer: open a web page (7:23)"
        );
        assert!(plain(&unanswered_line("shell", "agent_run", "12:04")));
        assert_eq!(
            unanswered_line("browser", "go", ""),
            "You didn\u{2019}t answer: open a web page"
        );
    }

    #[test]
    fn the_destination_names_who_answers_and_no_model() {
        assert_eq!(
            destination_line("Sends your message and conversation context to: Groq (free) \u{b7} openai/gpt-oss-20b"),
            "Answered online by Groq (free)"
        );
        assert_eq!(
            destination_line("Stays on this machine \u{b7} qwen3.5-4b"),
            "Answered on this computer"
        );
        assert_eq!(destination_line(""), "");
    }

    #[test]
    fn the_menus_four_labels() {
        assert_eq!(mode_words("plan"), ("Plan", "Can read. Cannot make changes."));
        assert_eq!(mode_words("ask").0, "Ask");
        assert_eq!(mode_words("auto").0, "Auto");
        assert!(!mode_words("auto").1.contains("Commands need permission"));
        assert_eq!(
            mode_words("bypass_all"),
            ("Bypass", "Nothing will ask. This includes sending mail and deleting things for good.")
        );
        // The legacy value is Auto, never Bypass.
        assert_eq!(mode_words("bypass"), mode_words("auto"));
    }

    #[test]
    fn only_the_person_names_the_assistant() {
        assert_eq!(assistant_name(" Robin "), "Robin");
        assert_eq!(assistant_name("Piper"), "Piper");
        assert_eq!(assistant_name(" Pi "), "Yantrik");
        assert_eq!(assistant_name("pi"), "Yantrik");
        assert_eq!(assistant_name("  "), "Yantrik");
    }

    #[test]
    fn the_name_comes_from_the_setting_with_a_fallback() {
        assert_eq!(chip_words("Pi", "ask"), "Ask");
        assert_eq!(chip_words("", "ask"), "Ask");
        assert_eq!(doing_tile("Robin"), "What Robin is doing");
        assert_eq!(doing_tile(""), "What Yantrik is doing");
    }

    /// No screen string says "Mind", "Plan", "Auto" or "Bypass" as a label in the surfaces this
    /// change owns.
    #[test]
    fn no_screen_label_says_mind_plan_auto_or_bypass() {
        let files = [
            include_str!("../../yantrik-ui-slint/ui/components/bar/mode_chip.slint"),
            // The mode menu is not here: it uses the modes' own words, Plan, Ask, Auto and Bypass (#1687).
            include_str!("../../yantrik-ui-slint/ui/components/quick_settings.slint"),
        ];
        for slint in files {
            for line in slint
                .lines()
                .map(str::trim)
                .filter(|l| !l.starts_with("//"))
            {
                for key in ["label:", "title:", "text:"] {
                    if let Some(rest) = line.strip_prefix(key) {
                        let said = rest.trim();
                        for banned in [
                            "\"Mind",
                            "\"Plan\"",
                            "\"Auto\"",
                            "\"Bypass\"",
                            "\"Minds\"",
                            "\"Ask\"",
                        ] {
                            assert!(
                                !said.starts_with(banned),
                                "{banned} is still a label: {line}"
                            );
                        }
                    }
                }
            }
        }
    }
}
