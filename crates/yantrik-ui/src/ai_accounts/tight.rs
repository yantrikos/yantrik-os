//! An account whose allowance is tight: a free tier that allows a few requests a minute or a day
//! (`yantrik_ml::provider::pool::tiers::FreeTier::is_tight`, the one place that decides it). The
//! gateway keeps what the companion starts by itself from it, and the account says so.

use yantrik_ml::provider::pool::tiers::{self, allows_words, Counts, Limit, Refill, RequestsHeader, Reset, Scope};

use super::account::{Account, Source};

impl Account {
    /// The request limit that makes `model` of this account tight. At an address of ours whose row says what its requests
    /// header counts, the day the account said itself decides (`yantrik_gateway::learned`): a paid key says 1,000 or more, in
    /// the free row or typed in. Before it has said one, a free tier has the limit its row says and a saved account none.
    fn tight_limit(&self, model: &str) -> Option<Limit> {
        self.tight_limit_with(crate::gateway::learned_day(&self.id, model))
    }

    /// [`Self::tight_limit`], with the day the account has said (if it has).
    fn tight_limit_with(&self, said_per_day: Option<u64>) -> Option<Limit> {
        let row = (self.source == Source::Free).then(|| tiers::tier(&self.provider_type)).flatten();
        let at = row.or_else(|| tiers::tier_at(&self.base_url));
        match said_per_day.filter(|_| at.is_some_and(|t| t.requests_header == RequestsHeader::Day)) {
            Some(amount) => tiers::tight_day(amount)
                .then_some(Limit { counts: Counts::Requests, amount, reset: Reset::UtcMidnight, scope: Scope::PerModel, refill: Refill::Fixed }),
            None => row?.tight_limit().copied(),
        }
    }

    /// Whether the companion's own calls are kept from `model` of this account.
    pub fn tight(&self, model: &str) -> bool {
        self.tight_limit(model).is_some()
    }
}

/// The sentence a tight account's detail gains, in the tier's own number, or the one its own
/// answer gave; `None` when it is not tight.
pub fn words(account: &Account) -> Option<String> {
    sentence(account.tight_limit(&account.saved_model)?)
}

fn sentence(limit: Limit) -> Option<String> {
    let allows = allows_words(&limit)?;
    Some(format!(
        "It allows {allows}, so the companion uses it only for what you ask and does not learn from conversations or think by itself on it."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_accounts::account::{accounts, Account};
    use std::collections::BTreeSet;
    use yantrik_ml::provider::pool::tiers::FREE_TIERS;

    fn free(id: &str) -> Account {
        // OpenRouter, the tight tier, needs its key kept to be listed; Kilo needs none.
        let kept: BTreeSet<String> = ["openrouter".to_string(), "groq".to_string()].into();
        accounts(&[], FREE_TIERS, &kept, &BTreeSet::new())
            .into_iter()
            .find(|a| a.provider_type == id)
            .unwrap_or_else(|| panic!("{id} is not listed"))
    }

    #[test]
    fn a_tight_tier_is_tight_and_says_so_with_its_own_number() {
        let tight = free("openrouter");
        assert!(tight.tight("any"));
        assert_eq!(
            words(&tight).as_deref(),
            Some("It allows 50 requests a day, so the companion uses it only for what you ask and does not learn from conversations or think by itself on it.")
        );
    }

    #[test]
    fn a_tier_that_is_not_tight_says_nothing() {
        let kilo = free("kilo");
        assert!(!kilo.tight("any"));
        assert_eq!(words(&kilo), None);
    }

    #[test]
    fn a_saved_account_is_tight_only_when_its_own_answer_says_so_at_a_tiers_address() {
        let mut saved = free("openrouter");
        saved.source = Source::Saved;
        assert!(saved.tight_limit_with(None).is_none() && saved.tight_limit_with(Some(50)).is_none(), "openrouter's row does not say what the header counts");
        // A typed-in Groq: nothing is known until it has said.
        let mut groq = free("groq");
        groq.source = Source::Saved;
        assert!(groq.tight_limit_with(None).is_none(), "not tight before its first answer");
        let said = |n| groq.tight_limit_with(Some(n)).and_then(sentence);
        assert_eq!(
            said(100).as_deref(),
            Some("It allows 100 requests a day, so the companion uses it only for what you ask and does not learn from conversations or think by itself on it.")
        );
        assert!(said(40).unwrap().contains("40 requests a day"), "the sentence uses the learned number");
        assert!(said(1_000).is_none() && said(101).is_none(), "a paid key says 1,000 or more");
        // An address that only looks like Groq's.
        groq.base_url = "https://api.groq.com.example.org/openai/v1".into();
        assert!(groq.tight_limit_with(Some(100)).is_none());
        groq.base_url = "https://example.org/v1".into();
        assert!(groq.tight_limit_with(Some(100)).is_none());
    }

    #[test]
    fn a_free_tier_is_tight_by_its_row_until_it_says_its_day_itself() {
        let groq = free("groq");
        assert_eq!(groq.tight_limit_with(None).map(|l| l.amount), Some(100), "the row's number");
        assert!(groq.tight_limit_with(Some(1_000)).is_none(), "a paid key in the free row");
        assert_eq!(groq.tight_limit_with(Some(40)).map(|l| l.amount), Some(40));
        assert_eq!(free("openrouter").tight_limit_with(Some(1_000)).map(|l| l.amount), Some(50), "nobody knows what its header counts");
    }

    #[test]
    fn the_name_of_one_of_our_tiers_accounts_is_the_only_free_name() {
        use crate::ai_accounts::account::free_tier_name;
        assert_eq!(free_tier_name("Groq (free)"), Some("Groq"));
        assert_eq!(free_tier_name("Groq"), None, "a saved account of that name is not ours");
        assert_eq!(free_tier_name("Groq (free) 2"), None);
        assert_eq!(free_tier_name(""), None);
    }
}
