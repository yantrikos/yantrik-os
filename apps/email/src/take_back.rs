//! The take-back for a draft a helper made with `compose` (#1554, #1545).
//!
//! `compose` fills the composer and answers with the draft's id and a key only this app can make.
//! The id comes from a random nonce minted at `compose` (kept with the draft, dropped at any edit, a
//! discard, a send or a replacement) and the hash of the text: a draft edited since, or an identical one the
//! person retyped, is not the one the receipt names, and the take-back finds nothing to discard. The shell's `take_back_draft` press brings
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

/// A draft Y made: the random nonce minted at `compose`, and the hash of the text it made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    nonce: String,
    text: String,
}

fn random() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    match std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
        Ok(()) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
        // No randomness, no nonce, no take-back: nothing is better than an id a helper could name.
        Err(_) => String::new(),
    }
}

fn hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The text of a draft, hashed. Different once it is edited.
fn text_hash(d: &Draft) -> String {
    hex(&format!("{}\n{}\n{}\n{}\n{}", d.to, d.cc, d.bcc, d.subject, d.body))
}

/// The nonce for the draft `compose` just made, or `None` when there is no source of randomness.
pub fn mint_made(d: &Draft) -> Option<Made> {
    let nonce = random();
    (!nonce.is_empty()).then(|| Made { nonce, text: text_hash(d) })
}

/// The id of the draft Y made: from the nonce and the text hash, so two drafts with the same words have
/// different ids and an edited one has another.
fn id_of(made: &Made) -> String {
    format!("draft-{}", &hex(&format!("{}:{}", made.nonce, made.text))[..32])
}

/// Whether `d` is the text Y made.
fn is_made_text(made: &Made, d: &Draft) -> bool {
    made.text == text_hash(d)
}

/// What `compose` adds to its answer: the object made and the one press that discards it. Nothing when the
/// draft has no nonce.
pub fn made(m: &Model) -> Value {
    let Some(made) = &m.composer.made else { return json!({}) };
    let id = id_of(made);
    let d = &m.composer.text;
    let label = if d.subject.trim().is_empty() { "Draft".to_string() } else { d.subject.clone() };
    json!({
        "object": { "kind": "draft", "id": id, "label": label },
        "take_back": { "action": "take_back_draft", "args": { "id": id, "key": crate::take_back_key::mint(&id) } },
    })
}

/// After every command: the nonce is kept only while the draft Y made is still where it was, unedited, and
/// not being sent. A draft edited, discarded, sent or replaced loses it, so a retyped identical draft is a
/// stranger to the old receipt.
pub fn settle(m: &mut Model) {
    let Some(made) = &m.composer.made else { return };
    let in_composer = m.composer.open && is_made_text(made, &m.composer.text);
    // Written, or on its way: Cancel closes the composer and queues the Save, which has not landed yet.
    let on_file = matches!(&m.composer.kept, Ok(Some(d)) if is_made_text(made, d)) || saving(m, made);
    // An open composer holding other, non-empty text is the person's edit of the draft Y made.
    let edited = m.composer.open && !m.composer.text.is_empty() && !in_composer;
    if m.composer.sending.is_some() || edited || !(in_composer || on_file) {
        m.composer.made = None;
    }
}

/// Whether a Save of the text Y made is writing or waiting: the closed composer still holds that text while it does.
fn saving(m: &Model, made: &Made) -> bool {
    let queued = matches!(&m.composer.queued, Some(FileOp::Save { draft, .. }) if is_made_text(made, draft));
    queued || (m.composer.writing && !m.composer.open && !m.composer.text.is_empty() && is_made_text(made, &m.composer.text))
}

const WHY: &str = "Ask the person first.";

/// Why `compose` would reach something of the person's, or `None` when it reaches nothing: the composer is
/// closed or empty, there is no saved draft, and nothing is marked as possibly sent.
pub fn would_reach(m: &Model) -> Option<String> {
    let c = &m.composer;
    if c.open && !c.text.is_empty() {
        return Some(format!("You have a draft open; I'd replace it. {WHY}"));
    }
    if c.writing || c.queued.is_some() {
        return Some(format!("A draft is being saved; I'd write over it. {WHY}"));
    }
    if c.sending.is_some() || c.unsure || c.kept_unsure {
        return Some(format!("A draft may already have been sent; I'd replace it. {WHY}"));
    }
    match &c.kept {
        Ok(None) => {}
        Ok(Some(_)) => return Some(format!("You have a saved draft; I'd replace it. {WHY}")),
        Err(_) => return Some(format!("The saved draft could not be read, so I cannot tell what I'd replace. {WHY}")),
    }
    c.unsent_at_start.as_ref().map(|_| format!("There is an unsent message waiting for you; I'd replace it. {WHY}"))
}

const NOT_MINE: &str = "That is not a take-back this app made, so nothing was discarded.";
const GONE: &str = "That draft is no longer there as it was made (it may have been sent, discarded or changed). Nothing was discarded.";
const SAVING: &str = "A draft is being saved; try again in a moment. Nothing was discarded.";

/// Discard the draft `id` if `key` is the one this app made for it and it is still unsent as made.
pub fn take_back(m: &mut Model, id: &str, key: &str, fx: &mut Effects<Email>) -> Result<(), Refused> {
    if !crate::take_back_key::opens(id, key) {
        return Err(Refused::new("not_taken_back", NOT_MINE));
    }
    if m.composer.sending.is_some() {
        return Err(Refused::new("not_taken_back", "A message is being sent, so nothing was discarded. A message that went cannot be taken back."));
    }
    // Only the draft this app made, as it was made: its nonce is kept with it and dropped at any edit.
    let Some(made) = m.composer.made.clone().filter(|made| id_of(made) == id) else {
        return Err(Refused::new("not_taken_back", GONE));
    };
    // A Save Draft or Cancel is still writing: what it lands is not known yet, and nothing is cleared meanwhile.
    if m.composer.writing || m.composer.queued.is_some() {
        return Err(Refused::new("not_taken_back", SAVING));
    }
    // The person is editing it: an open composer with other, non-empty text. Not Y's draft any more.
    if m.composer.open && !m.composer.text.is_empty() && !is_made_text(&made, &m.composer.text) {
        m.composer.made = None;
        return Err(Refused::new("not_taken_back", GONE));
    }
    // In the composer only while it is still open: a message that was sent leaves its text behind in a closed one.
    let in_composer = m.composer.open && !m.composer.text.is_empty() && is_made_text(&made, &m.composer.text);
    let on_file = matches!(&m.composer.kept, Ok(Some(d)) if is_made_text(&made, d));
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
    m.composer.made = None;
    m.answer = json!({ "discarded": label, "id": id });
    fx.settle(Ok(()));
    Ok(())
}
