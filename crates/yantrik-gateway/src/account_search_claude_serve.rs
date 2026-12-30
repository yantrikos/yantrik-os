//! What is made of Claude's answer to a search (#2121, step 2): the status, then the blocks. Every failure is a sentence of ours, never
//! Claude's text and never the key; an error that came inside a 200 is as much a failure as one that came as a status.

use std::time::Duration;

use crate::account_search::Hit;
use crate::account_search_claude::{self as claude, Code, Failure};
use crate::account_search_http::Answered;
use crate::account_search_price::cents_per_search;
use crate::log::Call;
use crate::policy::{Refusal, Target};
use crate::server::Gateway;

/// How long an account rests when its administrator has switched web search off.
const A_DAY: Duration = Duration::from_secs(24 * 3600);

impl Gateway {
    /// Claude's `answered`, as results or as a refusal; the tokens and the cost of a search that ran go into `call`.
    pub(crate) fn claude_result(&self, target: &Target, answered: Answered, call: &mut Call) -> Result<Vec<Hit>, Refusal> {
        let who = target.provider.as_str();
        let Answered { status, body, retry_after } = answered;
        match status {
            200..=299 => {}
            // A search that the account's administrator has switched off is a 400: the account rests for the day.
            400 => {
                self.holds.rest(&target.account, A_DAY);
                return Err(Refusal::new(403, "search_not_allowed", format!("This {who} account does not allow web search.")));
            }
            401 | 403 => return Err(Refusal::new(502, "search_key_refused", format!("{who} did not accept its key for the search."))),
            429 => {
                self.holds.refuse(&target.account, retry_after);
                return Err(Refusal::new(429, "search_busy", format!("{who} says its limit is reached for now.")));
            }
            _ => return Err(Refusal::new(502, "search_failed", format!("{who} could not run the search."))),
        }
        if let Some((read, written)) = claude::tokens_used(&body) {
            (call.prompt_tokens, call.completion_tokens) = (read, written);
        }
        // A billed search may have no usable addresses. An explicit tool error isn't a search.
        let parsed = claude::parse(&body);
        if !matches!(parsed, Err(Failure::Tool(_))) {
            let ran = claude::searches_run(&body).unwrap_or(u64::from(parsed.is_ok()));
            call.cost_cents = cents_per_search().saturating_mul(u32::try_from(ran).unwrap_or(u32::MAX));
        }
        match parsed {
            Ok(hits) => Ok(hits),
            Err(Failure::Unreadable) => Err(Refusal::new(502, "search_unreadable", format!("{who}'s answer to the search could not be read."))),
            Err(Failure::NoResults) => Err(Refusal::new(502, "search_no_results", format!("{who} gave no search results."))),
            Err(Failure::Tool(Code::TooManyRequests)) => {
                self.holds.refuse(&target.account, None);
                Err(Refusal::new(429, "search_busy", format!("{who} says its limit is reached for now.")))
            }
            Err(Failure::Tool(Code::Unavailable)) => Err(Refusal::new(502, "search_unavailable", format!("{who}'s search is not available just now."))),
            Err(Failure::Tool(Code::BadInput)) => Err(Refusal::new(502, "search_words_refused", format!("{who} would not take these words for a search."))),
            Err(Failure::Tool(Code::MaxUsesExceeded | Code::Other)) => Err(Refusal::new(502, "search_failed", format!("{who} could not run the search."))),
        }
    }
}
