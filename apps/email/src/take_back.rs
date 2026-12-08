//! The take-back for a draft a helper made with `compose` (#1554, #1545).
//!
//! `compose` fills the composer and answers with the draft's id and a key only this app can make.
//! The id is a hash of the text, so it names the draft **as Y left it**: a draft edited since has
//! another id, and the take-back finds nothing to discard. The shell's `take_back_draft` press brings
//! both back and discards exactly that draft, and only while it is still unsent: a message that went,
//! one being sent, one whose outcome is not known, and anything that is not that draft are refused
//! and nothing is removed.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use yantrik_app::effects::Effects;
use yantrik_app::Refused;

use crate::model::{part, FileOp, Model};
use crate::state::Draft;
use crate::update::drafts::file_op;
use crate::Email;

/// The id of a draft: its text, hashed. Stable across a restart, and different once it is edited.
pub fn draft_id(d: &Draft) -> String {
    let text = format!("{}\n{}\n{}\n{}\n{}", d.to, d.cc, d.bcc, d.subject, d.body);
    let hex: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("draft-{}", &hex[..32])
}

/// What `compose` adds to its answer: the object made and the one press that discards it.
pub fn made(d: &Draft) -> Value {
    let id = draft_id(d);
    let label = if d.subject.trim().is_empty() { "Draft".to_string() } else { d.subject.clone() };
    json!({
        "object": { "kind": "draft", "id": id, "label": label },
        "take_back": { "action": "take_back_draft", "args": { "id": id, "key": crate::take_back_key::mint(&id) } },
    })
}

const NOT_MINE: &str = "That is not a take-back this app made, so nothing was discarded.";
const GONE: &str = "That draft is no longer there as it was made: it was sent, discarded or changed since. Nothing was discarded.";

/// Discard the draft `id` if `key` is the one this app made for it and it is still unsent as made.
pub fn take_back(m: &mut Model, id: &str, key: &str, fx: &mut Effects<Email>) -> Result<(), Refused> {
    if !crate::take_back_key::opens(id, key) {
        return Err(Refused::new("not_taken_back", NOT_MINE));
    }
    if m.composer.sending.is_some() {
        return Err(Refused::new("not_taken_back", "A message is being sent, so nothing was discarded. A message that went cannot be taken back."));
    }
    // In the composer only while it is still open: a message that was sent leaves its text behind in a closed one.
    let in_composer = m.composer.open && !m.composer.text.is_empty() && draft_id(&m.composer.text) == id;
    let on_file = matches!(&m.composer.kept, Ok(Some(d)) if draft_id(d) == id);
    if !in_composer && !on_file {
        return Err(Refused::new("not_taken_back", GONE));
    }
    // A draft whose message may already have gone is not discarded as if it were unsent.
    if (in_composer && m.composer.unsure) || (on_file && m.composer.kept_unsure) {
        return Err(Refused::new("not_taken_back", "That message may already have been sent, so nothing was discarded."));
    }
    let label = if in_composer { m.composer.text.subject.clone() } else { m.composer.kept.clone().ok().flatten().map(|d| d.subject).unwrap_or_default() };
    if in_composer {
        m.composer.text = Draft::default();
        m.composer.open = false;
        m.composer.status.clear();
        m.composer.announce_unsent = None;
        fx.changed(part::COMPOSE_TEXT);
        fx.changed(part::STATUS);
    }
    // The draft file is the person's where a Mind looks: it is not cleared from there.
    if on_file && !m.for_mind {
        file_op(m, FileOp::Clear { after_send: false, release_lane: false }, fx);
    }
    let label = if label.trim().is_empty() { "Draft".to_string() } else { label };
    m.answer = json!({ "discarded": label, "id": id });
    fx.settle(Ok(()));
    Ok(())
}
