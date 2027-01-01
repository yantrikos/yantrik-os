//! The local model gateway (#673): one OpenAI-compatible endpoint, owned by the OS, that every
//! mind is pointed at once and that forwards to whichever of the person's AI accounts a request
//! names. Keys never reach a harness: each is given a token for this gateway, and the gateway adds
//! the account's key as it forwards.
//!
//! ```text
//! GET  /v1/models              → the models this harness may use, `<account>/<model>`
//! POST /v1/chat/completions    → forwarded to the account; `stream: true` streams back
//!      Authorization: Bearer ygw-<64 hex>        (the harness's own token)
//!      {"model": "<account>/<model>", "effort": "easy|medium|high|xhigh", …}
//! ```
//!
//! `"model": "picked"` ([`PICKED`]) is whichever model the person picked for that mind in the
//! ask bar, resolved at each call.
//!
//! On 127.0.0.1:[`PORT`] only, and nothing else ([`server::bind`] refuses any other address, and
//! a connection from anywhere but loopback is closed unread). What it keeps:
//!
//! - **One token per harness** ([`tokens`]), minted by the OS and written into that harness's own
//!   config through `provider_handoff`, kept here as a SHA-256 only. A wrong token is a 401.
//! - **Private context goes where the person chose** ([`policy`]): per account, Share (sent
//!   unchanged), Private lane (a call carrying it is answered by a local model instead) or Off
//!   (refused, with the fix named); Private mode stops all model calls, including local calls.
//! - **Effort in the provider's own words** ([`body`]), with `yantrik_ml::model_caps`.
//! - **A fall to the private lane** ([`fall`], [`health`]): when the person allows it and an account
//!   is down before the first byte, the call is answered by their own private model, and said so.
//! - **A call fitted to its account** ([`fit`]): estimated before it is sent, waited for when it is the
//!   minute, shrunk when it is the size, moved to the private lane when nothing fits, and said so.
//! - **A day's limits kept** ([`budget`], [`day`]): what each account has been sent today is counted against its published daily limits, the companion's own share is capped, a call the day cannot take goes to a sibling model or is refused in the gateway's words, and its answer length is fitted.
//! - **Every call logged without its content** ([`log`]): harness, account, model, effort, status,
//!   tokens and time, for the honest status and the audit view.

pub mod account_search;
pub mod account_search_client;
pub mod account_search_http;
pub mod account_search_claude;
mod account_search_claude_serve;
pub mod account_search_price;
mod account_search_serve;
pub mod account_search_source;
pub use account_search_serve::SHELL;
pub mod ahead;
pub mod asked;
pub mod body;
pub mod budget;
pub mod fit;
mod context;
pub use context::SUMMARISED;
pub mod health;
mod history;
pub mod hold;
pub mod http;
pub mod log;
pub mod now;
pub mod offline;
pub mod pace;
pub mod policy;
pub mod route;
pub mod server;
pub mod tokens;
pub mod upstream;
mod messages;
mod carry_on;
mod interrupt;
mod recovery;
pub mod quiet;
mod stall;
#[cfg(test)]
mod stall_tests;
#[cfg(test)]
mod interrupt_tests;
mod day;
mod said;
pub mod cards;
pub mod spent;
pub mod switch;
mod usage;
mod fall;
mod refused_param;
pub mod refused_store;
mod resend;
mod thinking;
mod tool_names;
mod own_search;
mod own_search_models;
pub use own_search_models::searches_alone_at;
mod wait;
pub mod learned;
pub mod waiting;

#[cfg(test)]
mod account_search_tests;
#[cfg(test)]
mod account_search_claude_tests;
#[cfg(test)]
mod account_search_source_tests;
#[cfg(test)]
mod account_search_rest_tests;
#[cfg(test)]
mod own_search_tests;
#[cfg(test)]
mod own_search_models_tests;
#[cfg(test)]
mod searching_alone_tests;
#[cfg(test)]
mod account_search_vault_tests;
#[cfg(test)]
mod own_search_fields_tests;
#[cfg(test)]
mod asked_tests;
#[cfg(test)]
mod home_only_tests;
#[cfg(test)]
mod ask_once_tests;
#[cfg(test)]
mod day_tests;
#[cfg(test)]
mod said_tests;
#[cfg(test)]
mod fall_tests;
#[cfg(test)]
mod fall_gate_tests;
#[cfg(test)]
mod fall_review_tests;
#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod hold_tests;
#[cfg(test)]
mod offered_tests;
#[cfg(test)]
mod pace_tests;
#[cfg(test)]
mod move_tests;
#[cfg(test)]
mod claude_gateway_tests;
#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
mod refused_param_tests;
#[cfg(test)]
mod resend_tests;
#[cfg(test)]
mod toolcall_tests;
#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wait_tests;
#[cfg(test)]
mod waiting_tests;
#[cfg(test)]
mod learned_tests;

/// The gateway's port, fixed and documented (docs/harness.md, "Yantrik models"): harness configs
/// name it, and the Mind's kernel table opens exactly it (deploy/yantrik-os/yantrik-update,
/// MIND_LOOPBACK_PORTS).
pub const PORT: u16 = 7460;

/// Where it listens.
pub const ADDR: &str = "127.0.0.1:7460";

/// The model id that means "the model the person picked for this mind in the ask bar": what a
/// harness that never reads a turn's options is configured with, so a pick takes effect on its
/// next call without its config being written again.
pub const PICKED: &str = "picked";

/// What a harness puts in `base_url`.
pub fn base_url() -> String {
    format!("http://{ADDR}/v1")
}

pub use policy::{Decision, Refusal, Sharing, Target};
pub use day::DayLine;
pub use fit::Room;
pub use messages::Way;
pub use server::{Accounts, Gateway, ModelInfo};
pub use tokens::{Grant, Tokens};
