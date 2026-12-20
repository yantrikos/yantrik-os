//! `mail.new` as an agenda entry. The title is made here by plain code from the labels; nothing
//! of the mail is in it. The entry waits for a model that does not exist yet (slice I2), so it is
//! inert: `salience::ranked` leaves it out, which keeps it out of `told` and `describe`.

use crate::agenda::salience::UrgencyFn;
use crate::agenda::store::NewEntry;
use crate::agenda::{Kind, NextStep, State};

use super::signal::{Sender, Signal};

/// The agenda `source` of every mail entry; its `source_id` is the signal's group key.
pub const SOURCE: &str = "mail";
/// The signal kind this module understands.
pub const KIND_NEW: &str = "mail.new";
/// The reason a renumbered mailbox's entry carries.
pub const REVIEW_REASON: &str = "the mailbox was renumbered; check this one by hand";

/// Nothing outranks real work: mail's urgency is flat and low until a judge says otherwise.
const URGENCY: f64 = 0.2;

pub fn title(s: Sender) -> &'static str {
    match s {
        Sender::Known => "Mail from someone you write to",
        Sender::Stranger => "Mail from a new sender",
        Sender::Own => "Mail from your own address",
    }
}

/// The entry a first signal of a group makes. Never public: the title is generic, but the entry
/// is still the person's mail.
pub fn entry(s: &Signal) -> NewEntry {
    NewEntry {
        source: SOURCE,
        source_id: s.group_key.clone(),
        kind: Kind::Mail,
        title: title(s.labels.sender).to_string(),
        title_public: false,
        state: State::WaitingModel,
        next_step: if s.needs_review { NextStep::Person } else { NextStep::Model },
        urgency: UrgencyFn::Constant { value: URGENCY },
        due_at: None,
        confidence: 0.5,
        hold_until: 0.0,
        created_at: Some(s.at as f64),
    }
}
