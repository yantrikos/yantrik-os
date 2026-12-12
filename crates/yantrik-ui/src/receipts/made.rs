//! What an app says a helper made, and what the shell's own pass made (#1545, #1557): the receipt for the
//! thing, written once. Split from `receipts.rs`, whose private items it uses as a child module.

use super::*;

/// The programs that may say an app made something, by app: the installed program the kernel names for
/// the caller of `record_made` (`control_receipts`). One row for each app that has a row in
/// [`take_back_for`].
pub const MADE_BY: &[(&str, &str)] = &[("calendar", "yantrik-calendar"), ("notes", "yantrik-notes"), ("email", "yantrik-email")];

/// The app whose installed program `is_it` says is calling: the first row of [`MADE_BY`] it answers for.
pub fn app_of(is_it: impl Fn(&str) -> bool) -> Option<&'static str> {
    MADE_BY.iter().find(|(_, binary)| is_it(binary)).map(|(app, _)| *app)
}

/// The installed program of `app`, which must answer a press for it ([`MADE_BY`]).
pub fn program_of(app: &str) -> Option<&'static str> {
    MADE_BY.iter().find(|(a, _)| *a == app).map(|(_, binary)| *binary)
}

/// How long after a receipt for an act was written the app's word that it made something is joined to it
/// (rather than being a receipt of its own).
const JOIN_WITHIN: u64 = 120;

/// What a receipt names as the helper when the shell could not identify the caller.
pub const UNIDENTIFIED: &str = "someone the shell could not identify";

/// What the app said, besides the object and the key.
pub struct Said<'a> {
    pub action: &'a str,
    /// The helper as the app or its answer named it ("agent mind:7"; else what the app saw of the caller).
    pub claimed: &'a str,
    /// The helper as the shell sorted the caller (`mind_view::classify`): "the companion", "Hermes", "an agent".
    pub verified: &'a str,
    /// The agent the shell verified for this report, or empty. The app is never given the agent's token, so
    /// the report of a call that carried one cannot name it; it is joined to the receipt of the act (which
    /// has it) or kept with none.
    pub agent: &'a str,
    /// The shell sorted the caller as the built-in companion, by the own-pid path only (`control_receipts::sort_caller`).
    pub companion: bool,
    /// SHA-256 of the act's arguments (`unasked_audit::sha_of`); a report joins only on this.
    pub args_sha: &'a str,
    /// The grant (card id) the act spent: an asked act joins the receipt of that card, and only that one.
    pub grant: &'a str,
}

/// An app says it made `object` by `action`, for a helper, and kept `key` for its take-back (`record_made`).
/// The shell has already established which app is speaking and sorted the caller. One receipt for the thing:
/// it completes a receipt written for the same act a moment ago (a spent grant, a line for an act run
/// unasked) that has no object yet **and the same hash of arguments**, else it is a receipt of its own that
/// names this helper. Said again for the same object it changes nothing, in any file of today. `false` when
/// the table has no take-back for it (an unknown app, action, kind or key).
pub fn made(app: &str, object: Object, key: &str, said: &Said<'_>) -> bool {
    made_at(&path(), app, object, key, said)
}

pub(super) fn made_at(file: &Path, app: &str, object: Object, key: &str, said: &Said<'_>) -> bool {
    let action = said.action;
    if take_back_for(app, action, &object, key).is_none() {
        return false;
    }
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    // In any file of the day, so a retry after a rotation does not make a second receipt for the object.
    if has_object(file, app, &object) {
        return true;
    }
    let now = crate::mind_mode::unix_now();
    let hash = Some(said.args_sha).filter(|h| !h.is_empty());
    let all = fold(file);
    // Open receipts of this app and action, with no object yet, written a moment ago.
    let open = |r: &&Receipt| r.app == app && r.action == action && r.object.is_none() && r.state == State::Done && now.saturating_sub(r.unix) <= JOIN_WITHIN && r.source != "made";
    let found = if !said.grant.is_empty() {
        // An asked act: the receipt of the card it spent, whatever else matches.
        all.iter().rev().filter(open).find(|r| r.card.as_deref() == Some(said.grant))
    } else {
        // An act run without asking: the same arguments, and the same helper. Two helpers who made the same act
        // at the same time are told apart by who each receipt names; when that does not settle it, none is joined.
        let same: Vec<&Receipt> = all.iter().rev().filter(open).filter(|r| hash.is_some() && r.args_sha.as_deref() == hash && r.card.is_none()).collect();
        // When the shell named the helper, only a receipt written for that helper can be this one's, even when it
        // is the only open one: helper B's report must not take helper A's receipt.
        let pool: Vec<&Receipt> = if said.verified == UNIDENTIFIED { same } else { same.into_iter().filter(|r| names(&r.claimed, said.verified)).collect() };
        match pool.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    };
    let id = match found {
        Some(r) => r.id.clone(),
        None => {
            let draft = Draft { source: "made", claimed: said.claimed, verified: said.verified, agent: said.agent, companion: said.companion, app, action, card: None, args_sha: hash, sent: false, object: None, recipients: Vec::new() };
            match write_unlocked(file, draft) {
                Some(id) => id,
                None => return false,
            }
        }
    };
    let line = json!({ "kind": "object", "id": id, "key": key, "object": { "kind": object.kind, "id": object.id, "label": object.label } });
    match append(file, &line) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(error = %e, "could not add an object to a receipt");
            false
        }
    }
}

/// Whether the helper a receipt was written for (`claimed`, as the act's requester said it) is the one the shell
/// sorted the caller as: the same words, either way round, ignoring case.
fn names(claimed: &str, sorted: &str) -> bool {
    let (a, b) = (claimed.trim().to_lowercase(), sorted.trim().to_lowercase());
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Whether a receipt of `app` already names `object`, in the live file or a file renamed today.
fn has_object(file: &Path, app: &str, object: &Object) -> bool {
    day_files(file).iter().any(|f| fold(f).iter().any(|r| r.app == app && r.object.as_ref().is_some_and(|o| o.id == object.id && o.kind == object.kind)))
}

/// The shell's own pass made `object` (a promise read from a note, Hold Y S4): the same kind of receipt as
/// [`made`] writes, for a thing no app made, so with no app's key there is no take-back ("cannot"; the line
/// in the note is where it is undone). One receipt for the object: said again it changes nothing. `false`
/// when it could not be written.
pub fn made_own(app: &str, action: &str, object: Object) -> bool {
    made_own_at(&path(), app, action, object)
}

pub(super) fn made_own_at(file: &Path, app: &str, action: &str, object: Object) -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if has_object(file, app, &object) {
        return true;
    }
    let draft = Draft { source: "made", claimed: "the shell", verified: "the shell's own pass", agent: "", companion: false, app, action, card: None, args_sha: None, sent: false, object: Some(object), recipients: Vec::new() };
    write_unlocked(file, draft).is_some()
}

/// Something left this machine by the companion's hand (a push to Google): a receipt in the state `sent`
/// that counts in `left_today`, naming where it went. No object and no take-back: it cannot be called back.
pub fn left(app: &str, action: &str, to: &str, who: &str, companion: bool, copy: Option<(&str, &str)>) -> bool {
    left_at(&path(), app, action, to, who, companion, copy)
}

/// `copy` is (the object here, its copy there): kept as a line of its own, so that Take back of the object can
/// remove the copy ([`copy_of`]).
pub(super) fn left_at(file: &Path, app: &str, action: &str, to: &str, who: &str, companion: bool, copy: Option<(&str, &str)>) -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((object, remote)) = copy.filter(|(o, r)| !o.is_empty() && !r.is_empty()) {
        // Told again (the companion asks more than once when the shell is slow) it changes nothing.
        if has_copy(file, app, object, remote) {
            return true;
        }
        if let Err(e) = append(file, &json!({ "kind": "google_copy", "app": app, "object": object, "remote": remote })) {
            tracing::warn!(error = %e, "could not keep where the copy of an event went");
        }
    }
    let recipients = clean(to).into_iter().collect();
    write_unlocked(file, Draft { source: "pushed", claimed: who, verified: who, agent: "", companion, app, action, card: None, args_sha: None, sent: true, object: None, recipients }).is_some()
}

/// The `google_copy` lines of today's files for `app`'s object `object`: (the copy's id there).
fn copies(file: &Path, app: &str, object: &str) -> Vec<String> {
    day_files(file)
        .iter()
        .filter_map(|f| read_bounded(f))
        .flat_map(|t| t.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>())
        .filter(|v| v["kind"] == "google_copy" && v["app"] == app && v["object"] == object)
        .filter_map(|v| v["remote"].as_str().map(str::to_string))
        .collect()
}

fn has_copy(file: &Path, app: &str, object: &str, remote: &str) -> bool {
    copies(file, app, object).iter().any(|r| r == remote)
}

/// Where the copy of `app`'s object `object` went (its id there), if it was pushed. Only for the app that
/// pushed it: another app's object with the same id has no copy.
pub(super) fn copy_of(file: &Path, app: &str, object: &str) -> Option<String> {
    copies(file, app, object).into_iter().next()
}
