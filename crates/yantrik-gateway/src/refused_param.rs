//! A model that will not take a sampling parameter the caller sent (`top_p` is deprecated for this
//! model): the same call is sent again without exactly the parameters the provider named, as often as
//! a refusal names another one the body still carries, and the union is remembered for the model once
//! a resend is answered. The matcher is
//! `yantrik_ml::refusal::refused_params`, the one the companion's own clients use.
//!
//! This is a resend like every other: routed again before it goes ([`Gateway::resolve_again`]), so
//! a tier switched Off, Private mode or a changed route stops it; it is bounded by the five sampling parameters; and
//! nothing but the named parameters leaves the body. The day's ledger is settled once, on the call
//! that ends, so the refused first try (which cost nothing) is never counted against a quota.

use std::io::{Cursor, Read};

use serde_json::Value;

use crate::body;
use crate::log::Call;
use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;
use crate::upstream::Reply;

/// The most of a 400 that is read to see what it refuses.
const ERROR_PEEK: u64 = 16 * 1024;
/// What the first try is logged with, and what the second is marked with.
/// The most models remembered as refusing a parameter (as `yantrik_ml::refusal` caps its own).
pub(crate) const MOST_REMEMBERED: usize = 64;
pub(crate) const PARAM_REFUSED: &str = "param_refused";

impl Gateway {
    /// A 400 that names sampling parameters the call still carries as ones the model will not take is
    /// answered by sending the call again without those. Providers refuse one parameter at a time, so
    /// this goes on while each refusal names a parameter the body still carries: every resend drops at
    /// least one of the [`body::DROPPABLE`] ones, so it is bounded by their number. The 400 arrives whole
    /// before any stream starts, so a streamed call is asked again the same way. Any other 400 is
    /// returned as it came. `body` is left as the last call sent it. Every refused call keeps its own
    /// row in the call log (same `rid`, as it was sent); `call` carries the last, marked
    /// `resent_why: param_refused`.
    pub(crate) fn resend_without_refused(&self, grant: &Grant, asked: &str, target: &Target, body: &mut Value, mut reply: Reply, call: &mut Call) -> Result<Reply, Refusal> {
        let mut all_dropped: Vec<&'static str> = Vec::new();
        loop {
            let mut peek = Vec::new();
            let _ = (&mut reply.body).take(ERROR_PEEK).read_to_end(&mut peek);
            let refused = body::refused_params(&peek, body);
            let dropped = body::drop_params(body, &refused);
            if dropped.is_empty() {
                let rest = std::mem::replace(&mut reply.body, Box::new(std::io::empty()));
                reply.body = Box::new(Cursor::new(peek).chain(rest));
                return Ok(reply);
            }
            // This call, as it was sent and ended: counts and names only. Built before anything is
            // noted on `call`, so it is logged even when the resend is then stopped.
            let mut first = call.clone();
            first.status = reply.status;
            first.outcome = PARAM_REFUSED.into();
            self.log.record(first);
            crate::server::note_dropped(call, dropped.clone());
            all_dropped.extend(dropped);
            let bytes = serde_json::to_vec(body).map_err(|_| Refusal::new(400, "bad_request", "The request could not be re-encoded."))?;
            // Asked again: the person may have switched the account Off since the last send.
            let fresh = self.resolve_again(grant, asked, target)?;
            call.resent_why = Some(PARAM_REFUSED.into());
            reply = self.upstream.chat(&fresh.base_url, fresh.key.as_deref(), &bytes).map_err(|u| Refusal::new(502, u.code, u.message))?;
            if reply.status == 400 {
                continue;
            }
            // Remembered for every harness only when dropping them was the difference. The error text
            // can echo what a caller sent, so a 400 alone is one caller's word; a success without the
            // parameters is the provider's. What is remembered is the union of every call's.
            if (200..300).contains(&reply.status) {
                let model_id = format!("{}/{}", target.account, target.model);
                if let Ok(mut remembered) = self.params_refused.lock() {
                    // The key holds a model string a helper chooses: past the cap a new model is
                    // still resent on each call, just not remembered.
                    if remembered.contains_key(&model_id) || remembered.len() < MOST_REMEMBERED {
                        let entry = remembered.entry(model_id.clone()).or_default();
                        entry.extend(all_dropped.iter().filter(|p| !entry.contains(p)).collect::<Vec<_>>());
                        self.params_refused.save(&remembered);
                    }
                }
                tracing::info!(model = %model_id, params = ?all_dropped, "the model's provider refused these parameters; they are sent no more");
            }
            return Ok(reply);
        }
    }
}
