//! What the gateway does when an account's day is spent and the call cannot stay (#1532): carry on
//! with another of the person's models, by their choice or, when they asked for it and it is the
//! same privacy, by itself; otherwise hold the call, bounded, while the card is answered, and send
//! the same request on from where it stopped. A switch is never sticky: the next call asks for the
//! person's own model again, and the day's reset puts it back in use.

use serde_json::Value;

use crate::budget::{Daily, Today};
use crate::cards::{Card, Choice, Why};
use crate::log::Call;
use crate::policy::Target;
use crate::route;
use crate::server::Gateway;
use crate::spent::{first_auto, rank, Kind, SpentOption};
use crate::tokens::Grant;

/// The `moved_why` of a switch the person chose on the card.
pub const CHOSEN: &str = "chosen";
/// The `moved_why` of a switch made by itself because the person asked for that.
pub const AUTO: &str = "auto";

impl Gateway {
    /// The models the same call could go on with, in the order the person is offered them: every
    /// model of another account that can take it (what it needs, policy, the companion's rules, the
    /// day's room, the size) and is not down, refusing or out of requests this minute. Their own
    /// models are here too; whether a switch to one is allowed without asking is
    /// [`crate::spent::auto_allowed`]'s question.
    pub(crate) fn spent_options(&self, grant: &Grant, target: &Target, need: u64, body: &Value, mark: Option<&str>) -> Vec<SpentOption> {
        let same = self.said_standing(target).is_some_and(|s| s.counted != crate::said::Counted::Credit);
        let mut found = Vec::new();
        for (order, m) in self.accounts.models().iter().enumerate() {
            let Some(r) = route::parse(&m.id) else { continue };
            // Another model of a typed-in key's own account, whose day is spent: offered, not taken by itself (it may
            // cost more). Not when the account has no credit: no model of it has any.
            let itself = r.account == target.account;
            if itself && (!same || r.model == target.model) {
                continue;
            }
            if !itself && (!self.accounts.offered(&r.account) || self.health.is_down(&r.account) || self.holds.refusing(&r.account).is_some()) || self.minute_spent(&r.account, &r.model) {
                continue;
            }
            let Some((other, daily, today)) = self.takes_the_call(grant, m, &r, need, body, mark) else { continue };
            let kind = if other.at_home() {
                Kind::Own
            } else if daily.is_none() {
                Kind::Paid
            } else {
                Kind::Free
            };
            found.push(SpentOption { id: m.id.clone(), provider: other.provider.clone(), kind, local: other.at_home(), room: daily.tokens_left(&today), order });
        }
        rank(found)
    }

    /// `target`'s day cannot take the call: where it goes instead, or `Err` with the options that
    /// were offered (none when there was nothing to offer, or nobody to ask). The person's own
    /// answer is waited for here, up to [`crate::cards::HOLD_FOR`].
    pub(crate) fn move_on(&self, grant: &Grant, target: &Target, need: u64, body: &Value, call: &mut Call, daily: &Daily, today: &Today) -> Result<(String, Target), Vec<SpentOption>> {
        let mark = call.asked.clone();
        let mark = mark.as_deref();
        // What the companion started by itself never asks the person and never leaves its account.
        if crate::asked::by_itself(grant, mark) {
            return Err(Vec::new());
        }
        let options = self.spent_options(grant, target, need, body, mark);
        // Only a person who asked for it is switched without being asked, by the rule the card's
        // own button follows ([`crate::spent::first_auto`]): a free account with room, off this
        // computer like the one it leaves. Never a paid account, never one with no known day.
        if self.accounts.auto_switch(&grant.harness) {
            let chosen = first_auto(target.at_home(), &options).and_then(|o| {
                let r = route::parse(&o.id)?;
                let t = self.accounts.target(&r.account, &r.model).ok()?;
                self.resolve_again(grant, &o.id, &t).ok().map(|t| (o.id.clone(), t))
            });
            if let Some(moved) = chosen {
                call.moved_why = Some(AUTO.into());
                return Ok(moved);
            }
        }
        if options.is_empty() || !self.accounts.asks_the_person() {
            return Err(options);
        }
        let (why, named) = match self.said_standing(target) {
            Some(s) if s.counted == crate::said::Counted::Credit => (Why::NoCredit, false),
            Some(s) => (Why::Day, s.resets_in.is_some()),
            None => (Why::FreeDay, true),
        };
        let card = Card { id: 0, harness: grant.harness.clone(), provider: target.provider.clone(), from_local: target.at_home(), resets_in: today.resets_in, why, named, options: options.clone(), need };
        tracing::info!(harness = %grant.harness, options = options.len(), kind = daily.end.words(), "the day is spent; asking the person where to carry on");
        if let Some(Choice::Switch { model, .. }) = self.holds.cards.ask(card) {
            let chosen = route::parse(&model).and_then(|r| self.accounts.target(&r.account, &r.model).ok());
            // Asked again as every resend is: what was true when the card was drawn may not be now.
            if let Some(other) = chosen.filter(|t| self.resolve_again(grant, &model, t).is_ok()) {
                call.moved_why = Some(CHOSEN.into());
                return Ok((model, other));
            }
        }
        Err(options)
    }
}
