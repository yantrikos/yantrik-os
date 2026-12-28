//! "Make, never change" (#1554): the one list of the actions that make a new thing, and the one
//! question asked of it.
//!
//! Pranab's decision of 7 December 2026: Y may **make** a new thing without a card (a draft, a new
//! calendar event, a new note). Every **change**, every **send** and every **delete** still needs a
//! pressed card. The rule rests on the person being able to take back what was made, so a make
//! action is exempt only while its app **publishes** the take-back for it: the app's own
//! `shell_only` action, listed here by name and published by the app's `describe` under
//! `take_backs` (names only; nothing a caller can press, `app.act` refuses it to everyone).
//!
//! # How the shell reads it
//!
//! `request_approval` reads `describe` (it already does, for the grade), asks [`backed_by`] with the
//! names published there, and hands the answer to `Modes::decide` as `Declared::take_back`. A listed
//! make whose app does not publish its take-back (an installed build from before it existed, a
//! withdrawn one) is treated as an action that "runs whatever it is given": asked about in Ask and
//! Auto, answered by a session rule, never in either bypass. The grade and the app's own "cannot
//! be undone" still decide first: nothing here makes an action *quieter* than its grade says, and
//! nothing off this list is exempt.
//!
//! The door (`gate::decide`) does not read this list: it runs inside the app, which has its own
//! take-back by construction, so the shell's reading of the published surface is the check that can
//! fail.
//!
//! An action that makes something and also changes something else, or that leaves the machine, is
//! not "make" and is not here. A make that would reach an existing item (Email's `compose` over a
//! draft the person has) refuses in the app and does not make anything.

/// One make action and the take-back action its app publishes for it.
pub struct Make {
    pub app: &'static str,
    pub action: &'static str,
    /// The app's `shell_only` take-back action. A `yantrik-ui` test holds this equal to what
    /// `receipts::take_back_for` presses, so a row added there cannot be forgotten here.
    pub take_back: &'static str,
}

/// The make actions that may run without a card. Nothing else is exempt.
pub const MAKES: [Make; 3] = [
    Make { app: "calendar", action: "add_event", take_back: "take_back_event" },
    Make { app: "notes", action: "new_note", take_back: "take_back_note" },
    // A draft is never sent: the composer opens and the person sends it. Only when it reaches nothing.
    Make { app: "email", action: "compose", take_back: "take_back_draft" },
];

/// The folder under Documents where Y puts what it prepared. A file written into it is a make,
/// but it is judged by where it lands, not by an app and action, and it has no take-back row
/// (Discard moves the folder aside, it does not undo a write), so it is not exempt: out of scope here.
///
/// Look only is the shell's and the bridge's to enforce; a raw socket caller still reaches a
/// `standard` action at the door (`gate::SOCKET_FLOOR`, #43), so "Look only makes nothing" holds
/// for callers that go through the shell or the bridge.
pub const PREPARED_DIR: &str = "Prepared";

/// What a card and a receipt say of a listed make whose app gave no take-back.
pub const NO_TAKE_BACK: &str = "It makes something this app has no take-back for, so it asks first and cannot be taken back.";

/// What a receipt says of a listed make that ran with no take-back from its app: it never claims an ask that did not happen.
pub const RECEIPT_NO_TAKE_BACK: &str = "This app gave no take-back for it, so it cannot be taken back.";

/// Whether `app.action` is on the list.
pub fn is_make(app: &str, action: &str) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action)
}

/// The names of the take-back actions the list knows, for an app's `describe` to say which of them it has.
pub fn take_back_actions() -> impl Iterator<Item = &'static str> {
    MAKES.iter().map(|m| m.take_back).chain(CORRECTIONS.iter().map(|c| c.take_back))
}

/// The list as the shell publishes it to the bridge (`describe shell`, under `mind_mode.make_list`): the one
/// source `yos-mcp` reads, so the bridge's decision cannot name a make this list does not.
pub fn published() -> serde_json::Value {
    MAKES.iter().map(|m| serde_json::json!({ "app": m.app, "action": m.action, "take_back": m.take_back })).collect()
}

/// Whether `app.action` is a listed make whose app publishes its take-back (`published`: the names
/// in its `describe`'s `take_backs`). `false` for anything off the list, which is not this list's to quiet.
pub fn backed_by(app: &str, action: &str, published: &[String]) -> bool {
    MAKES.iter().any(|m| m.app == app && m.action == action && published.iter().any(|p| p == m.take_back))
}

/// What `describe` publishes beside an action, as the shell reads it for a card, in two fields that cannot be mixed up: the
/// names of the take-backs the app has (only names this OS knows, `take_back_actions()`, so an app cannot smuggle anything
/// else in) and the action's kind (#1576).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Published {
    pub take_backs: Vec<String>,
    /// `None` for an app still on `NOT_YET_DECLARED`; otherwise the kind, `change` when the action declares none.
    pub kind: Option<yantrik_ipc_contracts::action_kind::ActionKind>,
    /// The things an agent made through the app that it still holds, and how they stand (`describe`'s `state.own_events`, #2031).
    pub own_events: Vec<OwnEvent>,
}

/// One thing an agent made, as its app publishes how it stands: who made it (`agent <mind>:<conversation>`), and whether it
/// is untouched since and would stay inside the app. The shell weighs these against the agent it verified; the app checks
/// them again when it runs the action.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnEvent {
    pub id: String,
    pub maker: String,
    pub untouched: bool,
    pub inside: bool,
}

/// The most `own_events` one `describe` is read for.
const OWN_EVENTS_MAX: usize = 50;

/// Whether two taint scope ids name the same chat (`taint_scope::current(harness).id`: the Lens chat is always `<mind>:main`, the
/// person's + starts a new scope and the id of the agent stays): the scope the make was recorded in and the one the caller is in
/// now. `None` when either is not known, which is not a "no" but not a "yes" either.
fn same_chat(scopes: Option<(&str, &str)>) -> Option<bool> {
    scopes.filter(|(then, now)| !then.is_empty() && !now.is_empty()).map(|(then, now)| then == now)
}

/// The `Own` of a call to correct thing `id`: the facts the app published for it, set against `agent` (the identity the shell
/// verified, as `agent <mind>:<conversation>`; empty when none was) and the chat (`scopes`: where the make was recorded, where the
/// caller is now), and the two the shell holds itself. Anything not published, or published for another maker, is `false`.
pub fn own_for(published: &Published, id: &str, agent: &str, scopes: Option<(&str, &str)>, persons_turn: bool, untainted: bool) -> Own {
    let held = published.own_events.iter().find(|e| !id.is_empty() && e.id == id);
    Own {
        made_here: held.is_some_and(|e| !agent.trim().is_empty() && e.maker == agent) && same_chat(scopes) == Some(true),
        untouched: held.is_some_and(|e| e.untouched),
        inside: held.is_some_and(|e| e.inside),
        persons_turn,
        untainted,
    }
}

/// The make and the correction of this list whose answers a mind is given without the app's state fields (`answer_of` in `yos-mcp`).
pub const OWN_MARKS: [&str; 2] = ["calendar.add_event", "calendar.update_own_event"];

/// The marks of a conversation's private reads that a correction does not count (#2031): what the thing's own app left, whatever
/// the action. On a test desktop the Mind added an event, looked at the day to check itself, and from then on every "sorry, 16:30"
/// asked. A correction lets nothing leave (`Own::inside`), so what was read is no danger by itself; every other mark still counts,
/// because until there is a list of outside text (#2049) they are the only trace of a mail, a screen or a command's output that
/// could be steering it. For this one condition and nothing else: the marks stay in the scope.
pub const OWN_APP: &str = "calendar.";

/// Whether a conversation's marks (`taint_scope::Scope::read`) hold any read besides the ones [`OWN_APP`] left.
pub fn reads_beyond_own(read: &[String]) -> bool {
    read.iter().any(|mark| !mark.strip_prefix(OWN_APP).is_some_and(|action| !action.is_empty() && action.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')))
}

/// Whether a correction asks for what a conversation has taken in (#2031, #2049): any read besides [`OWN_APP`]'s, or **any** text from
/// outside (`taint_scope::Scope::outside`). Until the bridge's own reads of outside text are marked there too, the first half stays as
/// it was, so nothing skips a card that asks today; the second half only ever adds an ask.
pub fn correction_is_steered(read: &[String], outside: &[String]) -> bool {
    !outside.is_empty() || reads_beyond_own(read)
}

/// How the sentence of [`refused_before_card`] begins, so that the bridge hands it to the mind as it is (`OWN_REFUSED` in `yos-mcp`).
pub const REFUSED_PREFIX: &str = "OWN: ";

/// The taint scope a make is recorded in (#2031): the chat's, read only while a turn the person opened is still open for its maker
/// (`turn_open`). A make reported after the turn ended, or after the person's +, records nothing, and a correction of it asks.
pub fn scope_to_record(turn_open: bool, scope: impl FnOnce() -> Option<String>) -> Option<String> {
    if turn_open { scope() } else { None }
}

/// The sentence a correction is refused with before any card, when the app's own facts say no (#2031): an event it published
/// that this agent did not make in this chat, that somebody changed since, or that reaches outside the calendar. What is not known
/// (an event the app did not publish, a scope the shell cannot read) and what the shell alone holds stay a card. `asks` is whether
/// `update_event`, with the same arguments, raises a card in the mode the person set.
pub fn refused_before_card(app: &str, action: &str, args: &serde_json::Value, published: &Published, agent: &str, scopes: Option<(&str, &str)>, asks: bool) -> Option<String> {
    let id = args["id"].as_str().filter(|id| !id.is_empty())?;
    let held = published.own_events.iter().find(|e| e.id == id).filter(|_| is_correction(app, action))?;
    let facts_hold = same_chat(scopes) != Some(false) && held.maker == agent && held.untouched && held.inside;
    if facts_hold {
        return None;
    }
    let way = if asks { "raises a card the person answers" } else { "runs in this mode with no card" };
    Some(format!(
        "{REFUSED_PREFIX}{app}.{action} changes only what this agent made in this chat, that nobody has changed since, and that stays inside this calendar; {id} is not that, so it was not changed and no card was raised. `update_event` with the same arguments {args} changes any event, and {way}"
    ))
}

/// One read of one `describe` reply, so the take-back and the kind cannot come from two revisions of the app.
pub fn published_facts(app: &str, reply: &serde_json::Value, action: &str) -> Published {
    let known: Vec<&str> = take_back_actions().collect();
    let take_backs = reply["take_backs"].as_array().map(|l| l.iter().filter_map(|n| n.as_str()).filter(|n| known.contains(n)).map(String::from).collect()).unwrap_or_default();
    let kind = reply["actions"].as_array().and_then(|list| yantrik_ipc_contracts::action_kind::table_kind(app, list, action));
    let own_events = reply["state"]["own_events"].as_array().map(|l| {
        l.iter().take(OWN_EVENTS_MAX).filter_map(|e| {
            Some(OwnEvent { id: e["id"].as_str()?.to_string(), maker: e["maker"].as_str()?.to_string(), untouched: e["untouched"].as_bool() == Some(true), inside: e["inside"].as_bool() == Some(true) })
        }).collect()
    }).unwrap_or_default();
    Published { take_backs, kind, own_events }
}

/// Whether Ask me first puts a card up for `app.action` by its declared kind (#1576): `None` (a table that has not
/// declared kinds) leaves it to the grade; a `read` runs; a `make` runs only when it is on the list AND its app
/// published the take-back (`take_back`); every `change`, `send` and `delete` asks. The one rule both deciders apply:
/// the shell's `Modes::decide` and the bridge's `guard_act` (held to the same vectors in `make-vectors.json`).
pub fn asks_by_kind(kind: Option<yantrik_ipc_contracts::action_kind::ActionKind>, app: &str, action: &str, take_back: bool) -> bool {
    kind.is_some_and(|k| k.asks(is_make(app, action) && take_back))
}

/// One change a mind may make, without a card, to what it made itself in this chat (#2031).
pub struct Correction {
    pub app: &'static str,
    pub action: &'static str,
    /// The app's `shell_only` take-back for this change: it puts the earlier values back, only while the thing is still
    /// exactly as the change left it.
    pub take_back: &'static str,
}

/// The corrections that may run without a card, and only when every fact of [`Own`] holds. Nothing else is exempt:
/// not a delete, not a send, not `update_event`, not a change of a thing the person or a sync has touched.
pub const CORRECTIONS: [Correction; 1] = [
    Correction { app: "calendar", action: "update_own_event", take_back: "take_back_correction" },
];

/// Whether `app.action` is on the list of corrections.
pub fn is_correction(app: &str, action: &str) -> bool {
    CORRECTIONS.iter().any(|c| c.app == app && c.action == action)
}

/// Whether `app.action` is a listed correction whose app publishes its take-back (`published`: the names in its `describe`'s `take_backs`).
pub fn correction_backed(app: &str, action: &str, published: &[String]) -> bool {
    CORRECTIONS.iter().any(|c| c.app == app && c.action == action && published.iter().any(|p| p == c.take_back))
}

/// What must be true, besides the list and the take-back, for a correction to run without a card (#2031). Every fact is
/// established by the machine, never by the request, and every one is `false` until something says it is true: unknown
/// means a card. [`Own::default`] is "nothing known".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The thing was made by this very agent in this chat (the app's record, not the request).
    pub made_here: bool,
    /// Nobody else has changed it since: the person, a sync or another program.
    pub untouched: bool,
    /// The change stays inside the thing: it invites nobody, sends nothing and reaches no synced calendar.
    pub inside: bool,
    /// A turn the person opened for this agent is still open (`turn_now::persons_turn_open_for`).
    pub persons_turn: bool,
    /// The conversation is not tainted for this call.
    pub untainted: bool,
}

impl Own {
    /// Nothing is known: every fact false.
    pub const NOTHING: Own = Own { made_here: false, untouched: false, inside: false, persons_turn: false, untainted: false };

    /// Every fact holds.
    pub fn holds(self) -> bool {
        self.made_here && self.untouched && self.inside && self.persons_turn && self.untainted
    }
}

/// Whether `app.action` runs without a card as an own correction: it is on the list, its app publishes the take-back
/// for it (`take_back`), and all of [`Own`] holds. The one rule both deciders apply (`Modes::decide`, and the bridge by
/// asking the shell, which applies it); held to `own-vectors.json`.
pub fn corrects_unasked(app: &str, action: &str, take_back: bool, own: Own) -> bool {
    is_correction(app, action) && take_back && own.holds()
}

/// [`asks_by_kind`], for a call whose own-correction facts are known: a correction that [`corrects_unasked`] does not ask;
/// everything else is decided by its kind alone.
pub fn asks_by_kind_own(kind: Option<yantrik_ipc_contracts::action_kind::ActionKind>, app: &str, action: &str, take_back: bool, own: Own) -> bool {
    !corrects_unasked(app, action, take_back, own) && asks_by_kind(kind, app, action, take_back)
}

/// What is wrong with one app's action table as far as kinds go (#1576), for the one test each app runs over its own
/// table: an action with no kind (it would count as `change`, which is safe but is a hole in the declaration), a listed make
/// the app does not declare `make`, and an Ask decision that does not follow from the kind (a `read` that asks, a
/// `change`, `send` or `delete` that does not, a make that asks when listed or runs when not). Empty when it is sound.
pub fn kind_problems(app: &str, specs: &[yantrik_ipc_contracts::control_surface::Action]) -> Vec<String> {
    use yantrik_ipc_contracts::action_kind::ActionKind;
    let mut out = Vec::new();
    for spec in specs {
        let Some(kind) = spec.kind else {
            out.push(format!("{app}.{} declares no kind", spec.name));
            continue;
        };
        if is_make(app, &spec.name) && kind != ActionKind::Make {
            out.push(format!("{app}.{} is a listed make but declares `{}`", spec.name, kind.as_str()));
        }
        // With its take-back published, and without it.
        for backed in [true, false] {
            let asks = asks_by_kind(Some(kind), app, &spec.name, backed);
            let expected = match kind {
                ActionKind::Read => false,
                ActionKind::Make => !(is_make(app, &spec.name) && backed),
                ActionKind::Change | ActionKind::Send | ActionKind::Delete => true,
            };
            if asks != expected {
                out.push(format!("{app}.{} ({}, take_back {backed}) asks {asks}, expected {expected}", spec.name, kind.as_str()));
            }
        }
    }
    for m in MAKES.iter().filter(|m| m.app == app) {
        if !specs.iter().any(|s| s.name == m.action) {
            out.push(format!("{app}.{} is on the make list and not in the table", m.action));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_make_is_backed_only_by_the_take_back_its_app_publishes() {
        for m in &MAKES {
            assert!(is_make(m.app, m.action));
            assert!(backed_by(m.app, m.action, &said(&[m.take_back])), "{}.{}", m.app, m.action);
            assert!(!backed_by(m.app, m.action, &[]), "{}.{}: nothing published fails closed", m.app, m.action);
            assert!(!backed_by(m.app, m.action, &said(&["take_back_something_else"])), "{}.{}", m.app, m.action);
        }
        // Another make's take-back does not back this one.
        assert!(!backed_by("notes", "new_note", &said(&["take_back_event"])));
        assert_eq!(MAKES.map(|m| (m.app, m.action)), [("calendar", "add_event"), ("notes", "new_note"), ("email", "compose")]);
    }

    #[test]
    fn a_change_a_send_and_a_delete_are_not_makes_and_are_never_backed() {
        let all: Vec<String> = take_back_actions().map(String::from).collect();
        for (app, action) in [
            ("calendar", "update_event"), ("calendar", "delete_event"), ("calendar", "push_to_google"),
            ("calendar", "take_back_event"), ("notes", "append"), ("notes", "trash"),
            ("email", "send"), ("email", "mark_read"), ("shell", "send_mail"), ("shell", "change_item"),
        ] {
            assert!(!is_make(app, action) && !backed_by(app, action, &all), "{app}.{action} is not this list's to quiet");
        }
    }

    /// The bridge's fallback for a shell that does not publish the list (`MAKES_IF_UNREAD` in `yos-mcp`) names exactly
    /// these makes, so a make added here and forgotten there fails this test, not a person's Ask.
    #[test]
    fn the_bridges_fallback_names_the_same_makes() {
        let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
        let start = bridge.find("MAKES_IF_UNREAD = (").expect("the fallback is in the bridge");
        let table = bridge[start..].lines().next().unwrap();
        for m in &MAKES {
            assert!(table.contains(&format!("(\"{}\", \"{}\", \"{}\")", m.app, m.action, m.take_back)), "{}.{} is missing from MAKES_IF_UNREAD", m.app, m.action);
        }
        assert_eq!(table.matches("(\"").count(), MAKES.len(), "the bridge names a make this list does not");
        let published = published();
        assert_eq!(published.as_array().unwrap().len(), MAKES.len());
        assert_eq!(published[1], serde_json::json!({ "app": "notes", "action": "new_note", "take_back": "take_back_note" }));
    }

    /// The bridge names the same corrections (`CORRECTIONS` in `yos-mcp`), so one added here and forgotten there fails this test.
    #[test]
    fn the_bridge_names_the_same_corrections() {
        let bridge = include_str!("../../../deploy/yantrik-os/yos-mcp");
        let start = bridge.find("\nCORRECTIONS = (").expect("the bridge names them") + 1;
        let table = bridge[start..].lines().next().unwrap();
        for c in &CORRECTIONS {
            assert!(table.contains(&format!("(\"{}\", \"{}\")", c.app, c.action)), "{}.{} is missing from CORRECTIONS in the bridge", c.app, c.action);
        }
        assert_eq!(table.matches("(\"").count(), CORRECTIONS.len(), "the bridge names a correction this list does not");
        let marks = bridge.lines().find(|l| l.starts_with("OWN_MARKS = (")).expect("the bridge names the marks a correction does not count");
        let names: Vec<String> = OWN_MARKS.iter().map(|m| format!("\"{m}\"")).collect();
        assert_eq!(marks, format!("OWN_MARKS = ({})", names.join(", ")), "the bridge and the list name the same two marks");
        assert!(bridge.contains(&format!("\nOWN_APP = \"{OWN_APP}\"\n")), "the bridge does not count the same app's marks");
        assert!(bridge.contains(&format!("\nOWN_REFUSED = \"{REFUSED_PREFIX}\"\n")), "the bridge knows how the refusal before a card begins");
    }

    #[test]
    fn a_kind_decides_the_ask_and_a_make_needs_the_list_and_its_take_back() {
        use yantrik_ipc_contracts::action_kind::ActionKind::*;
        assert!(!asks_by_kind(None, "notes", "append", false), "an undeclared table is left to its grade");
        assert!(!asks_by_kind(Some(Read), "notes", "search", false));
        assert!(!asks_by_kind(Some(Make), "notes", "new_note", true));
        assert!(asks_by_kind(Some(Make), "notes", "new_note", false), "no take-back published");
        assert!(asks_by_kind(Some(Make), "notes", "copy", true), "a make that is not on the list is not exempt");
        // An app cannot put a kind, or anything else, in the take-back names (review of #1584, finding 4).
        let sneaky = serde_json::json!({ "take_backs": ["kind:read", "take_back_note"], "actions": [{ "name": "append", "kind": "change" }] });
        let facts = published_facts("notes", &sneaky, "append");
        assert_eq!((facts.take_backs, facts.kind), (vec!["take_back_note".to_string()], Some(Change)));
        assert!(facts.own_events.is_empty());
        for k in [Change, Send, Delete] {
            assert!(asks_by_kind(Some(k), "notes", "append", true));
        }
        let reply = serde_json::json!({ "take_backs": ["take_back_note"], "actions": [{ "name": "new_note", "kind": "make" }, { "name": "append" }] });
        assert_eq!(published_facts("notes", &reply, "new_note").kind, Some(Make));
        assert_eq!(published_facts("notes", &reply, "append").kind, Some(Change));
        assert!(backed_by("notes", "new_note", &published_facts("notes", &reply, "new_note").take_backs));
        let bare = serde_json::json!({ "actions": [{ "name": "append" }] });
        assert_eq!(published_facts("notes", &bare, "append").kind, Some(Change), "no kind in a declared app is a change");
        assert_eq!(published_facts("an-app-nobody-listed", &bare, "append").kind, Some(Change), "so is an unknown app");
        assert_eq!(published_facts("weather", &bare, "append").kind, None, "an app still on the list is left to its grade");
    }

    fn all_true() -> Own {
        Own { made_here: true, untouched: true, inside: true, persons_turn: true, untainted: true }
    }

    /// #2031: each of the six conditions, with that one alone missing, is a card; with all of them it is not.
    #[test]
    fn a_correction_runs_only_when_every_condition_holds() {
        use yantrik_ipc_contracts::action_kind::ActionKind::Change;
        for c in &CORRECTIONS {
            assert!(!asks_by_kind_own(Some(Change), c.app, c.action, true, all_true()), "{}.{}: all six", c.app, c.action);
            assert!(asks_by_kind_own(Some(Change), c.app, c.action, false, all_true()), "1: no take-back published");
            assert!(asks_by_kind_own(Some(Change), c.app, c.action, true, Own::default()), "nothing known");
            let missing = [
                Own { made_here: false, ..all_true() },
                Own { untouched: false, ..all_true() },
                Own { inside: false, ..all_true() },
                Own { persons_turn: false, ..all_true() },
                Own { untainted: false, ..all_true() },
            ];
            for own in missing {
                assert!(asks_by_kind_own(Some(Change), c.app, c.action, true, own), "{own:?} is a card");
            }
        }
    }

    /// Only the list is quieted: every other change, send and delete asks whatever the facts say.
    #[test]
    fn a_fact_quiets_nothing_off_the_list_of_corrections() {
        use yantrik_ipc_contracts::action_kind::ActionKind::{Change, Delete, Send};
        for (kind, app, action) in [
            (Change, "calendar", "update_event"), (Delete, "calendar", "delete_own_event"), (Delete, "calendar", "delete_event"),
            (Send, "calendar", "push_to_google"), (Change, "notes", "append"), (Change, "notes", "set_content"), (Delete, "notes", "trash"),
        ] {
            assert!(!is_correction(app, action), "{app}.{action}");
            assert!(asks_by_kind_own(Some(kind), app, action, true, all_true()), "{app}.{action} still asks");
        }
        // A correction's take-back backs nothing else, and no make's take-back backs a correction.
        assert!(correction_backed("calendar", "update_own_event", &said(&["take_back_correction"])));
        assert!(!correction_backed("calendar", "update_own_event", &said(&["take_back_event"])));
        assert!(!correction_backed("calendar", "update_event", &said(&["take_back_correction"])));
        assert!(!backed_by("calendar", "update_own_event", &said(&["take_back_correction"])), "not a make");
        assert!(take_back_actions().any(|n| n == "take_back_correction"), "an app may publish it");
        // With no kind declared the grade decides, as for every action.
        assert!(!asks_by_kind_own(None, "calendar", "update_own_event", true, Own::default()));
    }

    /// The vectors both deciders are held to (`own-vectors.json`: the shell's `Modes::decide` in a `yantrik-ui` test, the bridge in `yos-mcp-selftest-own.py`).
    #[test]
    fn the_vectors_are_what_the_rule_says() {
        let vectors: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/own-vectors.json")).unwrap();
        for v in vectors["vectors"].as_array().unwrap() {
            let flag = |k: &str| v[k].as_bool().unwrap();
            let own = Own { made_here: flag("made_here"), untouched: flag("untouched"), inside: flag("inside"), persons_turn: flag("persons_turn"), untainted: flag("untainted") };
            let runs = corrects_unasked(v["app"].as_str().unwrap(), v["action"].as_str().unwrap(), flag("take_back"), own);
            assert_eq!(runs, v["expect"] == "run", "{}", v["id"]);
        }
    }

    /// The facts the app publishes are weighed against the agent the shell verified, and a fact not published is a fact not true.
    #[test]
    fn the_published_facts_of_an_event_are_set_against_the_verified_agent() {
        let reply = serde_json::json!({ "take_backs": ["take_back_correction"], "actions": [{ "name": "update_own_event", "kind": "change" }], "state": { "own_events": [
            { "id": "ev-1", "maker": "agent mind:7", "untouched": true, "inside": true },
            { "id": "ev-2", "maker": "agent mind:7", "untouched": false, "inside": true },
            { "id": "ev-3", "maker": "agent mind:7", "untouched": true },
            { "id": "ev-4", "maker": "agent mind:7", "untouched": "yes", "inside": 1 },
            { "maker": "agent mind:7" },
        ] } });
        let facts = published_facts("calendar", &reply, "update_own_event");
        let own = |id: &str, agent: &str| own_for(&facts, id, agent, Some(("s-1", "s-1")), true, true);
        assert!(own("ev-1", "agent mind:7").holds());
        assert!(!own("ev-1", "agent mind:8").made_here, "another conversation is another agent");
        assert!(!own("ev-1", "").made_here, "no verified agent");
        assert!(!own("ev-1", "forge.py").made_here, "a program is not the maker");
        assert!(!own("ev-2", "agent mind:7").untouched);
        assert!(!own("ev-3", "agent mind:7").inside, "a missing fact is false");
        assert!(!own("ev-4", "agent mind:7").untouched && !own("ev-4", "agent mind:7").inside, "only a boolean true counts");
        assert_eq!(own("ev-9", "agent mind:7"), Own { persons_turn: true, untainted: true, ..Own::NOTHING }, "an event the app did not publish");
        assert_eq!(own("", "agent mind:7").made_here, false);
        assert_eq!(own_for(&facts, "ev-1", "agent mind:7", Some(("s-1", "s-1")), false, true).holds(), false, "no open turn of the person");
        assert_eq!(own_for(&facts, "ev-1", "agent mind:7", Some(("s-1", "s-1")), true, false).holds(), false, "tainted");
        assert!(published_facts("calendar", &serde_json::json!({}), "update_own_event").own_events.is_empty());
        let many: Vec<_> = (0..80).map(|i| serde_json::json!({ "id": format!("e{i}"), "maker": "agent mind:7", "untouched": true, "inside": true })).collect();
        assert_eq!(published_facts("calendar", &serde_json::json!({ "state": { "own_events": many } }), "update_own_event").own_events.len(), 50, "bounded");
    }

    /// #2031, 1: Calendar publishes `own_events` inside `state`, where `describe` puts everything it knows; a list at the
    /// top of the reply is nobody's word, and so is one anywhere else.
    #[test]
    fn own_events_are_read_where_describe_puts_them() {
        let held = serde_json::json!([{ "id": "ev-1", "maker": "agent mind:7", "untouched": true, "inside": true }]);
        assert_eq!(published_facts("calendar", &serde_json::json!({ "state": { "own_events": held } }), "update_own_event").own_events.len(), 1);
        assert!(published_facts("calendar", &serde_json::json!({ "own_events": held }), "update_own_event").own_events.is_empty(), "not at the top");
        assert!(published_facts("calendar", &serde_json::json!({ "state": { "x": { "own_events": held } } }), "update_own_event").own_events.is_empty());
    }

    /// #2031, 2: what the same app left does not count against a correction, and nothing else is let through. The same marks give
    /// the same answer in the bridge (`yos-mcp-selftest-own.py` reads this table too).
    #[test]
    fn only_the_same_apps_marks_are_not_a_read_beyond() {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/own-vectors.json")).unwrap();
        let rows = table["marks"].as_array().expect("the table of marks");
        assert!(rows.len() >= 15, "{}", rows.len());
        for row in rows {
            let marks: Vec<String> = serde_json::from_value(row["read"].clone()).unwrap();
            assert_eq!(reads_beyond_own(&marks), row["counts"].as_bool().unwrap(), "{marks:?}");
        }
    }

    /// #2031, 3: "this chat" is the taint scope the make was recorded in, and the one the caller is in now; either unknown, or another, is not the same chat.
    #[test]
    fn the_same_chat_is_the_same_scope_on_both_sides() {
        let reply = serde_json::json!({ "state": { "own_events": [{ "id": "ev-1", "maker": "agent mind:main", "untouched": true, "inside": true }] } });
        let facts = published_facts("calendar", &reply, "update_own_event");
        let chat = |scopes: Option<(&str, &str)>| own_for(&facts, "ev-1", "agent mind:main", scopes, true, true);
        assert!(chat(Some(("s-1", "s-1"))).holds());
        assert!(!chat(Some(("s-1", "s-2"))).made_here, "after the person's +");
        assert!(!chat(Some(("", ""))).made_here, "an empty id is no scope");
        assert!(!chat(None).made_here, "no scope known, then or now");
    }

    /// #2031, 4: when the app's own facts say no, the shell refuses before a card, naming `update_event` with the same arguments.
    /// What it does not know (an event the app did not publish, a scope it cannot read) and what it alone holds (the turn, the
    /// taint) stay a card; nothing off the list is refused.
    #[test]
    fn a_correction_the_app_would_refuse_is_refused_before_any_card() {
        let reply = serde_json::json!({ "state": { "own_events": [
            { "id": "ok", "maker": "agent mind:main", "untouched": true, "inside": true },
            { "id": "edited", "maker": "agent mind:main", "untouched": false, "inside": true },
            { "id": "synced", "maker": "agent mind:main", "untouched": true, "inside": false },
            { "id": "theirs", "maker": "agent mind:other", "untouched": true, "inside": true },
        ] } });
        let facts = published_facts("calendar", &reply, "update_own_event");
        let refuse = |id: &str, scopes: Option<(&str, &str)>, asks: bool| {
            let args = serde_json::json!({ "id": id, "time": "16:30" });
            refused_before_card("calendar", "update_own_event", &args, &facts, "agent mind:main", scopes, asks)
        };
        let here = Some(("s-1", "s-1"));
        for (id, scopes) in [("edited", here), ("synced", here), ("theirs", here), ("ok", Some(("s-1", "s-2")))] {
            let why = refuse(id, scopes, true).unwrap_or_else(|| panic!("{id} is refused"));
            assert!(why.starts_with(REFUSED_PREFIX) && why.contains("`update_event`") && why.contains(r#""time":"16:30""#) && why.contains(id) && why.contains("raises a card"), "{why}");
            let quiet = refuse(id, scopes, false).expect("refused");
            assert!(quiet.contains("`update_event`") && quiet.contains("no card") && !quiet.contains("raises a card"), "{quiet}");
        }
        assert_eq!(refuse("ok", here, true), None, "every fact of the app holds: the card, or the run, is the rest of the rule's");
        assert_eq!(refuse("unknown", here, true), None, "not published: unknown is a card");
        assert_eq!(refuse("ok", None, true), None, "no scope known: a card");
        assert_eq!(refuse("ok", Some(("s-1", "")), true), None);
        assert_eq!(refuse("edited", None, true).is_some(), true, "a fact the app said no to does not wait for a scope");
        let args = serde_json::json!({ "id": "edited" });
        for (app, action) in [("calendar", "update_event"), ("calendar", "delete_own_event"), ("notes", "append")] {
            assert_eq!(refused_before_card(app, action, &args, &facts, "agent mind:main", here, true), None, "{app}.{action}");
        }
    }

    /// #2031, round three, 3: the chat a make is recorded in is read only while a turn the person opened is still open for its
    /// maker; else nothing is recorded, so a make reported after the person's + cannot put the old event into the new chat.
    #[test]
    fn the_chat_of_a_make_is_recorded_only_in_a_turn_the_person_opened() {
        assert_eq!(scope_to_record(true, || Some("s-1".into())), Some("s-1".to_string()));
        assert_eq!(scope_to_record(true, || None), None, "no scope known: nothing");
        assert_eq!(scope_to_record(false, || panic!("the scope is not even read when no turn is open")), None);
    }

    #[test]
    fn a_file_in_prepared_is_not_on_the_list() {
        assert_eq!(PREPARED_DIR, "Prepared");
        assert!(!MAKES.iter().any(|m| m.app == "files" || m.action.contains("write")));
    }

    /// #2049: text from outside makes a correction ask, and nothing that asked before stops asking. Before (`reads_beyond_own` alone)
    /// and after (`correction_is_steered`), row by row: with no outside text the two are the same.
    #[test]
    fn outside_text_makes_a_correction_ask_and_nothing_that_asked_before_stops() {
        let marks = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // (reads, outside, asked before, asked after)
        let table = [
            (vec![], vec![], false, false),
            (marks(&["calendar.add_event"]), vec![], false, false),
            (marks(&["calendar.add_event", "calendar.update_own_event"]), vec![], false, false),
            (marks(&["os_describe"]), vec![], true, true),
            (marks(&["calendar.add_event", "shell.read_screen"]), vec![], true, true),
            (marks(&["mail.read"]), vec![], true, true),
            (marks(&["calendar."]), vec![], true, true),
            (vec![], marks(&["web_search"]), false, true),
            (marks(&["calendar.add_event"]), marks(&["web_fetch"]), false, true),
            (marks(&["os_describe"]), marks(&["web_fetch"]), true, true),
            (vec![], marks(&["an unreadable record of this conversation"]), false, true),
        ];
        for (read, outside, before, after) in table {
            assert_eq!(reads_beyond_own(&read), before, "before: {read:?} {outside:?}");
            assert_eq!(correction_is_steered(&read, &outside), after, "after: {read:?} {outside:?}");
            if outside.is_empty() {
                assert_eq!(before, after, "no outside text: nothing that asked stops, nothing new asks: {read:?}");
            }
        }
    }
}
