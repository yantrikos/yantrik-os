//! The person's model choice. A snapshot names one mind, one account at one
//! address, and one model. No control action can answer this question.
use super::{choices, lock, menu, MindSeen, CHOICES};
use crate::ai_accounts::{
    self,
    account::Account,
    consent::{self, Consent, Sharing},
    forwarded,
    models::CatalogueModel,
};
use crate::gateway::forwards::{self, Destination};
use crate::provider_handoff;
use crate::wire::harness_provider;

pub(super) const CHANGED: &str = "The mind, model or account changed. Choose the model again.";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Pick {
    pub mind: String,
    pub name: String,
    pub model: CatalogueModel,
    pub account: Account,
    pub switch: bool,
    pub share: bool,
    pub words: String,
    pub title: String,
    destination: Option<Destination>,
}

fn label(value: &str) -> String {
    yantrik_invisible::shown_text(value)
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(72)
        .collect()
}

pub(super) fn current(mind: &MindSeen) -> String {
    if mind.builtin_runs_on.is_some() {
        return label(&mind.runs_on_words());
    }
    crate::wire::runs_on_card::current()
        .into_iter()
        .find(|r| r.id == mind.id)
        .map(|r| label(&r.provider.label()))
        .filter(|s| !s.is_empty() && s != "provider not reported")
        .unwrap_or_else(|| mind.runs_on_words())
}

impl Pick {
    pub fn read(mind: &MindSeen, id: &str) -> Result<Self, String> {
        let catalogue = ai_accounts::catalogue();
        let model = catalogue.find(id).filter(|m| menu::chat_model(&m.model)).ok_or(CHANGED)?;
        let accounts = ai_accounts::accounts();
        let a = accounts.iter().find(|a| a.id == model.account).ok_or(CHANGED)?;
        let consent = consent::load(&consent::path());
        let source = if mind.on_gateway { String::new() } else { current(mind) };
        Self::new(mind, &source, a, model, &consent, crate::private_mode::is_on())
    }

    pub fn new(mind: &MindSeen, source: &str, a: &Account, m: &CatalogueModel, consent: &Consent, private: bool) -> Result<Self, String> {
        let answers = forwarded::load(&forwarded::path());
        let judged = forwards::listed(a, m, &answers);
        let lane = consent::lane(consent, &ai_accounts::accounts());
        if let Some(why) = menu::held_for_press(mind, a, consent, private, &judged, lane.is_some()) {
            return Err(why.words(mind, a, consent.lane.is_some()));
        }
        if a.local && answers.unreadable {
            return Err(forwarded::UNREADABLE.into());
        }
        let room = crate::gateway::accounts::room_for(a, &m.model);
        if crate::harness_request::too_small(mind.request_need, &room) && !crate::harness_request::keeps_the_pick(&mind.id) {
            return Err(crate::harness_request::too_small_words(&mind.name, mind.request_need, &room));
        }
        let destination = Destination::new(a, &m.model);
        if judged.forwards != destination.is_some() {
            return Err(CHANGED.into());
        }
        let choice = judged.sharing.unwrap_or_else(|| crate::gateway::sharing(a, consent));
        let share = judged.unasked || (choice == Sharing::Off && !a.trains_on_prompts);
        let declined = match &destination {
            Some(d) => d.answer() == Some(Sharing::Off),
            None => consent.sharing.get(&a.id) == Some(&Sharing::Off),
        };
        let name = label(&mind.name);
        let model = label(&m.name);
        let account = label(&a.name);
        let mut lines = Vec::new();
        if !mind.on_gateway {
            let now = if source.is_empty() || source == "its own models" {
                format!("{name} uses its own settings.")
            } else {
                format!("{name} answers with {} through its own settings.", label(source))
            };
            if menu::uses_lane(mind, a, consent, &judged) {
                lines.push(format!("{now} It will use Yantrik models. Its memory stays."));
            } else {
                lines.push(format!("{now} From now on it uses {model} through your {account} account. Its memory stays."));
            }
        }
        if menu::uses_lane(mind, a, consent, &judged) {
            let id = lane.ok_or(CHANGED)?;
            lines.push(format!("Your private model {} will answer instead of {model}. Nothing goes to {account}.", label(&id)));
        }
        if share {
            if declined {
                lines.push(format!("You chose Don't share for {account}."));
            }
            if let Some(d) = &destination {
                lines.push(d.line.clone());
            }
            lines.push(format!("What you ask {name}, and what it knows about you, goes to {account}."));
            if lock(&super::SEEN).as_ref().is_some_and(|(_, seen)| seen.iter().any(|other| other.id != mind.id && other.on_gateway)) {
                lines.push(format!("Your other minds may then use {account} too."));
            }
        }
        Ok(Self {
            mind: mind.id.clone(),
            name,
            model: m.clone(),
            account: a.clone(),
            switch: !mind.on_gateway,
            share,
            words: lines.join("\n\n"),
            title: format!("Use {model}?"),
            destination,
        })
    }

    pub fn execute(&self) -> Result<(), String> {
        let plan = if self.switch {
            Some(
                harness_provider::plan_pick(&self.mind, &self.model.id)
                    .map_err(|_| format!("{} could not prepare the change. Check its connection and try again.", self.name))?,
            )
        } else {
            None
        };
        if super::choose::locked() || super::choose::live(&self.model.id)?.ne(self) {
            return Err(CHANGED.into());
        }
        self.commit(|| {
            if let Some(plan) = plan {
                provider_handoff::apply(&super::home(), &plan).map_err(|e| {
                    tracing::warn!(kind = yantrik_ipc_transport::service_kind(&e.to_string()), "mind did not take the chosen model");
                    format!("{} could not switch. Check that it is running and try again.", self.name)
                })?;
            }
            Ok(())
        })
    }

    /// Keep the former pick and sharing choice on a failed activation. A
    /// concurrent change from Settings always has precedence over rollback.
    pub fn commit(&self, activate: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let prior = consent::load(&consent::path());
        let before = self.destination.as_ref().and_then(Destination::answer);
        let (old, next) = {
            let mut picks = lock(&CHOICES);
            let mut next = picks.clone();
            next.pick_model_for(&self.mind, &self.model.id);
            let efforts = &self.model.caps.efforts;
            if !efforts.iter().any(|e| e.as_str() == next.of(&self.mind).effort) {
                next.pick_effort(&self.mind, efforts.get(1).or(efforts.first()).map(|e| e.as_str()).unwrap_or(""));
            }
            choices::save(&choices::path(), &next).map_err(|_| "Could not save your model. Check the settings folder.")?;
            (std::mem::replace(&mut *picks, next.clone()), next)
        };
        let mut shared = false;
        let result = (|| {
            if self.share {
                match &self.destination {
                    Some(d) => d.remember(Sharing::Share),
                    None => consent::set(&consent::path(), &self.account.id, Sharing::Share),
                }
                .map_err(|_| "Could not save sharing. Review AI accounts in Settings.")?;
                shared = true;
            }
            activate()
        })();
        if result.is_err() {
            let mut picks = lock(&CHOICES);
            if *picks == next {
                *picks = old;
                choices::save(&choices::path(), &picks).map_err(|_| "Check your model in Settings. The old choice could not be restored.")?;
            }
            drop(picks);
            if shared {
                if let Some(d) = &self.destination {
                    forwarded::undo_share(&d.id, &d.address, before)?;
                } else {
                    let mut now = consent::load(&consent::path());
                    if now.sharing.get(&self.account.id) == Some(&Sharing::Share) {
                        now.sharing.remove(&self.account.id);
                        if let Some(old) = prior.sharing.get(&self.account.id) {
                            now.sharing.insert(self.account.id.clone(), *old);
                        }
                        consent::save(&consent::path(), &now)?;
                    }
                }
            }
        }
        result
    }
}
